//! Console 1 Fader Mk III MIDI I/O: port-name matching (pure, tested) and the async engine
//! that opens real ports and bridges MIDI messages to/from the rest of the bridge (integration
//! code, manually verified — real hardware I/O can't be unit-tested, matches this project's
//! established `CLAUDE.md` testing philosophy of verifying live MIDI/WS handling by running it).
//!
//! See `index.js`'s `openSoftubeMidiInput`/`openSoftubeMidiOutput`/`tryOpenConsole1MidiPorts`/
//! `waitForConsole1MidiPorts` for the originals this ports.

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::time::Duration;

pub const MIDI_PORT_RESCAN_INTERVAL_MS: u64 = 1000;
/// Port name fragments in order of preference. First the virtual port of Softube On-Screen
/// Display, the only one that accepts a handshake since 2.6.48; then the Fader's own port, which
/// older versions use.
pub const DEFAULT_PREFERRED_PORT_NAMES: &[&str] =
    &["Softube OSD DAW", "Console 1 Fader Mk III DAW"];

/// Index of the port matching the most preferred of `preferred` -- pure, case-sensitive
/// substring matching.
pub fn find_matching_port_index(port_names: &[String], preferred: &[&str]) -> Option<usize> {
    preferred
        .iter()
        .find_map(|wanted| port_names.iter().position(|name| name.contains(wanted)))
}

/// What the MIDI thread reports to the bridge.
pub enum MidiEvent {
    /// A port pair was (re)connected; Console 1 may have lost everything it was sent.
    Connected { port_name: String },
    /// A raw message from Console 1.
    Message(Vec<u8>),
}

/// A command to the dedicated MIDI I/O thread.
pub enum MidiCommand {
    /// Send a raw (already-framed) SysEx message to Console 1.
    Send(Vec<u8>),
    /// Cleanly close both ports and stop the thread.
    Shutdown,
}

/// Handle to the running MIDI I/O engine — holds the outbound command sender and the thread
/// join handle. Send `MidiCommand::Shutdown` and then join `join_handle` to stop it cleanly —
/// this works correctly whether the thread is still searching for hardware or already
/// connected. Simply dropping this handle without sending `Shutdown` first also works (the
/// thread's `command_rx.recv()` returns `Err` once the sender drops, so it exits on its own),
/// but doesn't guarantee the thread has fully exited before your own code continues.
pub struct MidiEngineHandle {
    pub command_tx: std::sync::mpsc::Sender<MidiCommand>,
    pub join_handle: std::thread::JoinHandle<()>,
}

/// Spawn the MIDI thread. It connects to the best matching port pair, and keeps watching so it
/// reconnects when the port disappears, is recreated, or a better one shows up. Never gives up --
/// the GUI may start before the Fader or On-Screen Display does.
pub async fn spawn_midi_engine(
    preferred_names: &'static [&'static str],
    event_tx: tokio::sync::mpsc::UnboundedSender<MidiEvent>,
) -> MidiEngineHandle {
    let (command_tx, command_rx) = std::sync::mpsc::channel::<MidiCommand>();

    let join_handle = std::thread::spawn(move || {
        run_midi_io_thread(preferred_names, event_tx, command_rx);
    });

    MidiEngineHandle {
        command_tx,
        join_handle,
    }
}

/// Identity of the port pair currently best matching the preferred names. The ids change when a
/// port is destroyed and recreated (Softube On-Screen Display restarting), even though the name
/// stays the same.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PortKey {
    name: String,
    in_id: String,
    out_id: String,
}

trait MidiSink {
    fn send_bytes(&mut self, bytes: &[u8]);
}

impl MidiSink for (MidiInputConnection<()>, MidiOutputConnection) {
    fn send_bytes(&mut self, bytes: &[u8]) {
        if let Err(e) = self.1.send(bytes) {
            eprintln!("Failed to send SysEx to Console 1: {e}");
        }
    }
}

/// How long one wait for a command lasts before the loop looks at the ports and run loop again.
const COMMAND_WAIT: Duration = Duration::from_millis(20);

/// Owns the connection for the life of the engine: rescans every `rescan_interval`, (re)connects
/// whenever the best port pair differs from the connected one, and forwards commands. Sends
/// issued before the first connection are queued; sends issued between connections are dropped,
/// because `on_connected` makes the bridge resend its state.
fn run_port_loop<C: MidiSink>(
    command_rx: &std::sync::mpsc::Receiver<MidiCommand>,
    mut scan: impl FnMut() -> Option<PortKey>,
    mut connect: impl FnMut(&PortKey) -> Option<C>,
    mut on_connected: impl FnMut(&str),
    mut idle: impl FnMut(),
    rescan_interval: Duration,
) {
    let mut current: Option<(PortKey, C)> = None;
    let mut pending: Option<Vec<Vec<u8>>> = Some(Vec::new());
    let mut last_scan: Option<std::time::Instant> = None;

    loop {
        if last_scan.is_none_or(|at| at.elapsed() >= rescan_interval) {
            last_scan = Some(std::time::Instant::now());
            let best = scan();
            if best.as_ref() != current.as_ref().map(|(key, _)| key) {
                if current.take().is_some() {
                    println!("Console 1 MIDI port lost.");
                }
                if let Some(key) = best {
                    if let Some(mut sink) = connect(&key) {
                        for bytes in pending.take().unwrap_or_default() {
                            sink.send_bytes(&bytes);
                        }
                        on_connected(&key.name);
                        current = Some((key, sink));
                    }
                }
            }
        }

        match command_rx.recv_timeout(COMMAND_WAIT.min(rescan_interval)) {
            Ok(MidiCommand::Send(bytes)) => {
                if let Some((_, sink)) = current.as_mut() {
                    sink.send_bytes(&bytes);
                } else if let Some(queue) = pending.as_mut() {
                    queue.push(bytes);
                }
            }
            Ok(MidiCommand::Shutdown) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
        idle();
    }
}

fn run_midi_io_thread(
    preferred_names: &'static [&'static str],
    event_tx: tokio::sync::mpsc::UnboundedSender<MidiEvent>,
    command_rx: std::sync::mpsc::Receiver<MidiCommand>,
) {
    // CoreMIDI only refreshes this process's port list while the run loop of a thread holding a
    // notification client is pumped (see `src-tauri`'s `status_gather.rs`).
    #[cfg(target_os = "macos")]
    let _notify_client = coremidi::Client::new_with_notifications(
        "softube-ms-bridge-port-watch",
        |_: &coremidi::Notification| {},
    )
    .ok();

    println!("Looking for the Console 1 MIDI port (is Softube On-Screen Display running?)...");
    run_port_loop(
        &command_rx,
        || scan_ports(preferred_names),
        |key| try_connect(key, &event_tx),
        |name| {
            println!("Console 1 MIDI port connected: {name}");
            let _ = event_tx.send(MidiEvent::Connected {
                port_name: name.to_string(),
            });
        },
        || {
            #[cfg(target_os = "macos")]
            // SAFETY: reading the CoreFoundation run loop mode constant.
            unsafe {
                core_foundation::runloop::CFRunLoop::run_in_mode(
                    core_foundation::runloop::kCFRunLoopDefaultMode,
                    Duration::ZERO,
                    false,
                );
            }
        },
        Duration::from_millis(MIDI_PORT_RESCAN_INTERVAL_MS),
    );
}

fn scan_ports(preferred_names: &[&str]) -> Option<PortKey> {
    let midi_in = MidiInput::new("Softube MS Bridge").ok()?;
    let midi_out = MidiOutput::new("Softube MS Bridge").ok()?;
    let in_ports = midi_in.ports();
    let in_names: Vec<String> = in_ports
        .iter()
        .map(|p| midi_in.port_name(p).unwrap_or_default())
        .collect();
    let out_ports = midi_out.ports();
    let out_names: Vec<String> = out_ports
        .iter()
        .map(|p| midi_out.port_name(p).unwrap_or_default())
        .collect();
    let in_idx = find_matching_port_index(&in_names, preferred_names)?;
    let out_idx = find_matching_port_index(&out_names, preferred_names)?;
    Some(PortKey {
        name: in_names[in_idx].clone(),
        in_id: in_ports[in_idx].id(),
        out_id: out_ports[out_idx].id(),
    })
}

/// Connect both ports of `key`. Returns `None` on ANY failure (port gone again, connect
/// refused) so the next rescan simply retries.
fn try_connect(
    key: &PortKey,
    event_tx: &tokio::sync::mpsc::UnboundedSender<MidiEvent>,
) -> Option<(MidiInputConnection<()>, MidiOutputConnection)> {
    let mut midi_in = MidiInput::new("Softube MS Bridge").ok()?;
    let midi_out = MidiOutput::new("Softube MS Bridge").ok()?;
    let in_port = midi_in.find_port_by_id(&key.in_id)?;
    let out_port = midi_out.find_port_by_id(&key.out_id)?;
    midi_in.ignore(Ignore::None);
    let event_tx = event_tx.clone();
    let conn_in = midi_in
        .connect(
            &in_port,
            "Softube MS Bridge (in)",
            move |_, message, _| {
                let _ = event_tx.send(MidiEvent::Message(message.to_vec()));
            },
            (),
        )
        .ok()?;
    let conn_out = midi_out
        .connect(&out_port, "Softube MS Bridge (out)")
        .ok()?;
    Some((conn_in, conn_out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Sent = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

    struct FakeSink(String, Sent);

    impl MidiSink for FakeSink {
        fn send_bytes(&mut self, bytes: &[u8]) {
            self.1.borrow_mut().push((self.0.clone(), bytes.to_vec()));
        }
    }

    fn key(name: &str, id: &str) -> Option<PortKey> {
        Some(PortKey {
            name: name.to_string(),
            in_id: id.to_string(),
            out_id: id.to_string(),
        })
    }

    /// Runs the loop against a scripted sequence of scan results, one per rescan, sending one
    /// message after each scan and shutting down once the script ends.
    fn run_script(script: Vec<Option<PortKey>>) -> (Vec<String>, Vec<(String, Vec<u8>)>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let sent: Sent = Default::default();
        let mut connected = Vec::new();
        let mut script = script.into_iter();
        let mut tick = 0u8;
        run_port_loop(
            &rx,
            || match script.next() {
                Some(found) => {
                    tick += 1;
                    tx.send(MidiCommand::Send(vec![tick])).unwrap();
                    found
                }
                None => {
                    tx.send(MidiCommand::Shutdown).unwrap();
                    None
                }
            },
            |port: &PortKey| Some(FakeSink(port.in_id.clone(), sent.clone())),
            |name: &str| connected.push(name.to_string()),
            || {},
            Duration::ZERO,
        );
        let sent = sent.borrow().clone();
        (connected, sent)
    }

    #[test]
    fn sends_queued_before_the_first_connection_are_delivered_in_order() {
        let (_, sent) = run_script(vec![None, None, key("A", "1")]);
        let bytes: Vec<u8> = sent.iter().flat_map(|(_, b)| b.clone()).collect();
        assert_eq!(bytes, vec![1, 2, 3]);
    }

    #[test]
    fn an_unchanged_port_is_not_reconnected() {
        let (connected, _) = run_script(vec![key("A", "1"), key("A", "1"), key("A", "1")]);
        assert_eq!(connected, vec!["A"]);
    }

    #[test]
    fn a_recreated_port_with_the_same_name_is_reconnected() {
        let (connected, sent) = run_script(vec![key("A", "1"), key("A", "2")]);
        assert_eq!(connected, vec!["A", "A"]);
        assert_eq!(sent.last().unwrap().0, "2");
    }

    #[test]
    fn a_vanished_port_is_dropped_and_sends_meanwhile_are_discarded() {
        let (connected, sent) = run_script(vec![key("A", "1"), None, key("A", "2")]);
        assert_eq!(connected, vec!["A", "A"]);
        let bytes: Vec<u8> = sent.iter().flat_map(|(_, b)| b.clone()).collect();
        assert_eq!(bytes, vec![1, 3], "message 2 belongs to the dead session");
    }

    #[test]
    fn a_better_port_appearing_later_takes_over() {
        let (connected, _) = run_script(vec![key("hardware", "1"), key("virtual", "2")]);
        assert_eq!(connected, vec!["hardware", "virtual"]);
    }

    #[test]
    fn matches_exact_substring() {
        let names = vec!["Softube OSD DAW".to_string()];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            Some(0)
        );
    }

    #[test]
    fn matches_when_preferred_name_is_a_substring_of_a_longer_port_name() {
        let names = vec![
            "IAC Driver Bus 1".to_string(),
            "Softube OSD DAW Port 1".to_string(),
        ];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            Some(1)
        );
    }

    #[test]
    fn returns_first_match_when_multiple_ports_match() {
        let names = vec![
            "Softube OSD DAW A".to_string(),
            "Softube OSD DAW B".to_string(),
        ];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            Some(0)
        );
    }

    /// The On-Screen Display (2.6.48) denies the handshake on the hardware's own DAW port, which
    /// is enumerated before the virtual one.
    #[test]
    fn skips_the_hardware_daw_port_for_the_osd_virtual_port() {
        let names = vec![
            "Console 1 Fader Mk III DAW FA0000000000".to_string(),
            "Softube OSD DAW".to_string(),
        ];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            Some(1)
        );
    }

    #[test]
    fn falls_back_to_the_hardware_port_when_there_is_no_virtual_port() {
        let names = vec!["Console 1 Fader Mk III DAW FA0000000000".to_string()];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            Some(0)
        );
    }

    #[test]
    fn no_match_returns_none() {
        let names = vec!["Some Other Device".to_string()];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            None
        );
    }

    #[test]
    fn matching_is_case_sensitive() {
        let names = vec!["softube osd daw".to_string()];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            None
        );
    }

    #[test]
    fn empty_port_list_returns_none() {
        let names: Vec<String> = vec![];
        assert_eq!(
            find_matching_port_index(&names, DEFAULT_PREFERRED_PORT_NAMES),
            None
        );
    }
}
