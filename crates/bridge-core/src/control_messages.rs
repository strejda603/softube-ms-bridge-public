//! Decision logic for Console 1's control-channel messages (RESET/ENABLE/DISABLE/handshake
//! ack). Separates "what should happen" (pure, tested here) from "actually doing it" (async
//! engine glue in `bridge-cli`, a later task) — matching this migration's established pattern
//! of keeping decision logic pure and testable even when the actions it decides on require I/O.
//!
//! See `index.js`'s `handleConsole1ControlJson` for the original this ports. Parsing
//! `activeTracks` itself lives in `parse_meter_request` in this same file; applying it
//! (`meter indexes`, the metering2 subscribe request, `batchSendChangedMeters`) is
//! `runtime.rs`'s job -- see `handle_active_tracks_message` there.

use crate::lifecycle::Lifecycle;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedControlMessage {
    Reset,
    Enable,
    Disable,
    HandshakeAck,
    HandshakeDenied,
}

/// Parse a Console 1 SysEx-decoded JSON payload's control-channel shape, if it has one.
/// Returns `None` for anything else (including a track-update message, or an `activeTracks`
/// message — see `parse_meter_request`, a separate function in this same file).
pub fn parse_control_message(parsed: &Value) -> Option<ParsedControlMessage> {
    if let Some(cmd) = parsed.get("cmd").and_then(|v| v.as_str()) {
        match cmd {
            "RESET" => return Some(ParsedControlMessage::Reset),
            "ENABLE" => return Some(ParsedControlMessage::Enable),
            "DISABLE" => return Some(ParsedControlMessage::Disable),
            // Unrecognized cmd — don't early-return None here; fall through to the handshake
            // check below, matching JS's independent if-branches (index.js:3023-3079), not a
            // single terminal "cmd present means decide now" dispatch.
            _ => {}
        }
    }
    match parsed
        .get("handshake")
        .and_then(|h| h.get("ack"))
        .and_then(|a| a.as_bool())
    {
        Some(true) => Some(ParsedControlMessage::HandshakeAck),
        Some(false) => Some(ParsedControlMessage::HandshakeDenied),
        None => None,
    }
}

/// How Console 1 wants its meters, which depends on its software version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterTransport {
    /// DAW protocol 1.3 (2.6.48+, `activeTracks`): 14-bit MIDI CC, see `meter_cc`.
    MidiCc,
    /// Older versions (`activeMeters`): a `meter` field inside `trackBatch`.
    Sysex,
}

/// Parses a meter request, if present: `activeTracks` or the older `activeMeters`, each a list
/// of track IDs. Which key Console 1 uses decides the transport, so no version bookkeeping is
/// needed. Returns `None` if neither is an array.
///
/// With CC meters a track's position in the list is its meter index, so non-string entries
/// become empty strings rather than being dropped.
///
/// Deliberately independent of `parse_control_message`: `RESET`/`ENABLE`/`DISABLE` never reach
/// this check, but a `handshake.ack` message can carry both. Callers replicate that ordering
/// themselves (see `runtime.rs`'s `handle_inbound_midi_message`).
pub fn parse_meter_request(parsed: &Value) -> Option<(MeterTransport, Vec<String>)> {
    let (transport, arr) = [
        ("activeTracks", MeterTransport::MidiCc),
        ("activeMeters", MeterTransport::Sysex),
    ]
    .into_iter()
    .find_map(|(key, transport)| Some((transport, parsed.get(key)?.as_array()?)))?;
    let ids = arr
        .iter()
        .map(|v| v.as_str().unwrap_or_default().to_string())
        .collect();
    Some((transport, ids))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlAction {
    /// Disable OSD then resend the handshake (Console 1 cleared its object list, wants a
    /// full resend).
    ResendHandshake,
    /// The handshake was denied: offer the other protocol version.
    RetryHandshake,
    /// Force a full Console 1 re-sync — only meaningful while running (there's no Mixing
    /// Station data to resync from in standby).
    ScheduleFullResync,
    EnableOsd,
    DisableOsd,
    /// Only reachable via a handshake ack when running and the initial dump hasn't gone out yet.
    FinalizeInitialization,
}

/// Decide what actions a parsed control message implies, given the current bridge lifecycle
/// and whether the initial track dump has already been sent.
///
/// Actions are returned in the order the caller must execute them (e.g. Reset's `DisableOsd`
/// must run before `ResendHandshake`) — don't reorder or collect into an unordered structure.
pub fn decide_control_actions(
    msg: ParsedControlMessage,
    lifecycle: Lifecycle,
    has_sent_initial_dump: bool,
) -> Vec<ControlAction> {
    match msg {
        ParsedControlMessage::Reset => {
            let mut actions = vec![ControlAction::DisableOsd, ControlAction::ResendHandshake];
            if lifecycle == Lifecycle::Running {
                actions.push(ControlAction::ScheduleFullResync);
            }
            actions
        }
        ParsedControlMessage::HandshakeDenied => vec![ControlAction::RetryHandshake],
        ParsedControlMessage::Enable => vec![ControlAction::EnableOsd],
        ParsedControlMessage::Disable => vec![ControlAction::DisableOsd],
        ParsedControlMessage::HandshakeAck => {
            let mut actions = vec![ControlAction::EnableOsd];
            if !has_sent_initial_dump && lifecycle == Lifecycle::Running {
                actions.push(ControlAction::FinalizeInitialization);
            }
            actions
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_reset_command() {
        assert_eq!(
            parse_control_message(&json!({"cmd": "RESET"})),
            Some(ParsedControlMessage::Reset)
        );
    }

    #[test]
    fn parse_enable_and_disable_commands() {
        assert_eq!(
            parse_control_message(&json!({"cmd": "ENABLE"})),
            Some(ParsedControlMessage::Enable)
        );
        assert_eq!(
            parse_control_message(&json!({"cmd": "DISABLE"})),
            Some(ParsedControlMessage::Disable)
        );
    }

    #[test]
    fn parse_unknown_cmd_string_returns_none() {
        assert_eq!(
            parse_control_message(&json!({"cmd": "SOMETHING_ELSE"})),
            None
        );
    }

    #[test]
    fn unrecognized_cmd_falls_through_to_handshake_check() {
        // Matches JS's independent if-branches: an unrecognized cmd doesn't early-return None,
        // it falls through to check handshake.ack, same as if cmd were absent entirely.
        assert_eq!(
            parse_control_message(&json!({"cmd": "SOMETHING_ELSE", "handshake": {"ack": true}})),
            Some(ParsedControlMessage::HandshakeAck)
        );
    }

    #[test]
    fn parse_handshake_ack_true() {
        assert_eq!(
            parse_control_message(&json!({"handshake": {"ack": true}})),
            Some(ParsedControlMessage::HandshakeAck)
        );
    }

    #[test]
    fn parse_handshake_ack_false_is_a_denial() {
        assert_eq!(
            parse_control_message(&json!({"handshake": {"ack": false}})),
            Some(ParsedControlMessage::HandshakeDenied)
        );
        assert_eq!(
            decide_control_actions(
                ParsedControlMessage::HandshakeDenied,
                Lifecycle::Standby,
                false
            ),
            vec![ControlAction::RetryHandshake]
        );
    }

    #[test]
    fn parse_track_update_message_is_not_a_control_message() {
        assert_eq!(
            parse_control_message(&json!({"trackId": "ABCD1234", "volume": 0})),
            None
        );
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn active_tracks_asks_for_cc_meters_and_keeps_positions() {
        assert_eq!(
            parse_meter_request(&json!({"activeTracks": ["A", 42, null, "B"]})),
            Some((MeterTransport::MidiCc, ids(&["A", "", "", "B"])))
        );
    }

    #[test]
    fn active_meters_from_older_firmware_asks_for_sysex_meters() {
        assert_eq!(
            parse_meter_request(&json!({"activeMeters": ["A"]})),
            Some((MeterTransport::Sysex, ids(&["A"])))
        );
    }

    #[test]
    fn no_meter_request_without_either_array() {
        assert_eq!(parse_meter_request(&json!({"cmd": "RESET"})), None);
        assert_eq!(parse_meter_request(&json!({"activeTracks": "x"})), None);
    }

    #[test]
    fn reset_while_running_schedules_full_resync() {
        let actions = decide_control_actions(ParsedControlMessage::Reset, Lifecycle::Running, true);
        assert_eq!(
            actions,
            vec![
                ControlAction::DisableOsd,
                ControlAction::ResendHandshake,
                ControlAction::ScheduleFullResync
            ]
        );
    }

    #[test]
    fn reset_while_standby_does_nothing_extra() {
        let actions = decide_control_actions(ParsedControlMessage::Reset, Lifecycle::Standby, true);
        assert_eq!(
            actions,
            vec![ControlAction::DisableOsd, ControlAction::ResendHandshake]
        );
    }

    #[test]
    fn enable_just_enables_osd() {
        assert_eq!(
            decide_control_actions(ParsedControlMessage::Enable, Lifecycle::Standby, true),
            vec![ControlAction::EnableOsd]
        );
    }

    #[test]
    fn disable_just_disables_osd() {
        assert_eq!(
            decide_control_actions(ParsedControlMessage::Disable, Lifecycle::Running, true),
            vec![ControlAction::DisableOsd]
        );
    }

    #[test]
    fn handshake_ack_while_running_and_dump_not_yet_sent_finalizes_init() {
        let actions = decide_control_actions(
            ParsedControlMessage::HandshakeAck,
            Lifecycle::Running,
            false,
        );
        assert_eq!(
            actions,
            vec![
                ControlAction::EnableOsd,
                ControlAction::FinalizeInitialization
            ]
        );
    }

    #[test]
    fn handshake_ack_while_dump_already_sent_does_not_refinalize() {
        let actions =
            decide_control_actions(ParsedControlMessage::HandshakeAck, Lifecycle::Running, true);
        assert_eq!(actions, vec![ControlAction::EnableOsd]);
    }

    #[test]
    fn handshake_ack_while_standby_does_not_finalize_even_if_dump_not_sent() {
        // Same standby-leak concern noted above for Reset-while-standby — finalizing while
        // standby would create/activate every real channel slot, undoing standby's deactivation.
        let actions = decide_control_actions(
            ParsedControlMessage::HandshakeAck,
            Lifecycle::Standby,
            false,
        );
        assert_eq!(actions, vec![ControlAction::EnableOsd]);
    }
}
