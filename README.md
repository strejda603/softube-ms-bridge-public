# Softube Console 1 Fader MK III ↔ Mixing Station Bridge

[![Version](https://img.shields.io/badge/version-2.0.3-blue)](https://github.com/strejda603/softube-ms-bridge-public/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue)](https://github.com/strejda603/softube-ms-bridge-public/blob/main/LICENSE)
![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Windows-lightgrey)
[![Rust](https://img.shields.io/badge/rust-stable-orange?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![GUI](https://img.shields.io/badge/GUI-Tauri%20%2B%20Svelte-24C8DB?logo=tauri&logoColor=white)](https://tauri.app/)
[![Ko-fi](https://img.shields.io/badge/support-Ko--fi-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/K3N223V22V)

Rust bridge that connects Softube Console 1 Fader MK III (over SysEx MIDI) with the Mixing Station WebSocket API. Ships as a headless CLI (`bridge-cli`) and a Tauri desktop GUI (settings, presets, live logs).

It mirrors track state (name/color/volume/mute/solo/pan/selection + meters) and translates Console 1 controls into Mixing Station writes.

## Table of Contents

- [Requirements](#requirements)
- [Quick start (headless CLI)](#quick-start-headless-cli)
- [Desktop GUI](#desktop-gui)
- [What it supports](#what-it-supports)
- [Building the desktop app](#building-the-desktop-app)
- [Localization](#localization)
- [Update check](#update-check)
- [Track layout (banks + ordering)](#track-layout-banks--ordering)
- [Sends](#sends)
- [Console 1 versions](#console-1-versions)
- [Metering](#metering)
- [Bridge lifecycle (GUI mode)](#bridge-lifecycle-gui-mode)
- [Shutdown behavior](#shutdown-behavior)
- [Troubleshooting](#troubleshooting)
- [Support](#support)

## Requirements

- [Rust](https://www.rust-lang.org/tools/install) (stable toolchain, via `rustup`) — needed to build/run either binary
- [Node.js](https://nodejs.org/en) (current LTS) — only needed to build the Svelte frontend for the desktop GUI, not for the headless CLI
- Mixing Station with WebSocket API enabled/reachable (default is `ws://localhost:8080`)
- Softube On-Screen Display app installed and running (both Console 1 software generations are
  supported, see [Console 1 versions](#console-1-versions))
- Softube Console 1 Fader Mk III connected

## Quick start (headless CLI)

1. Build and run the headless bridge:

   `cargo run --package bridge-cli`

2. Confirm in the logs:

   - `Console 1 MIDI port connected: …` and `"handshake":{"ack":true}` (with `LOG_JSON=1`)
   - It connects to Mixing Station WebSocket

Configuration is read from `bridge-config.json` in the current directory (override the path with
the `BRIDGE_CONFIG_PATH` environment variable), with `MIXING_STATION_WS_URL` and `LOG_JSON`
environment variables taking precedence over the file when set. See
[`crates/bridge-config`](crates/bridge-config) for every supported field.

## Desktop GUI

The desktop app is built with [Tauri](https://tauri.app/) v2 (Rust shell) and
[Svelte](https://svelte.dev/) 5 (frontend) — settings, presets, and live logs, all in one window.

- Run in development mode:

  `npm install && npm run tauri dev`

- Run a built app: see [Building the desktop app](#building-the-desktop-app) below.

### Upgrading from the Electron app (1.x)

On start, the app imports the old app's settings and presets from `Softube Console 1 MS Bridge/`
in the user config directory (macOS: `~/Library/Application Support/`). Settings are imported only
while the new app has no saved settings, presets only while it has no presets folder, so nothing is
overwritten and deleted presets stay deleted. The old files are not changed. `bridge-cli` does not
import.

### Command-line arguments

All CLI flags are applied once, at launch, after the GUI's initial config load. A single-instance
lock is enforced, so running the app a second time just re-focuses the existing window instead of
opening a new one — the second launch's flags are not forwarded to the first.

| Flag | Effect |
|---|---|
| `--lang <code>` | Override the UI language for this launch only (e.g. `--lang cs`) — doesn't overwrite your saved language preference |
| `--preset <name>` | Load a saved preset by name (case-insensitive) before applying any other flag below |
| `--ws <url>` | Override the Mixing Station WebSocket URL for this launch (`ws://` prefix added automatically if omitted) |
| `--interval <ms>` | Override the metering interval for this launch (clamped to 30–1000ms) |
| `--log` | Enable JSON WS/MIDI logging for this launch |
| `--start` | Start the bridge automatically once the GUI has finished loading |
| `--stop` | Stop the bridge automatically once the GUI has finished loading (a no-op on a fresh launch, since nothing is running yet) |

`--start` and `--stop` given together cancel each other out (neither applies). `--preset`,
`--ws`, `--interval`, and `--log` are applied on top of the loaded preset (or the existing
config, if no preset matched), then `--start`/`--stop` runs last — a failed `--preset` load
suppresses `--start` so the bridge doesn't launch against an unintended config.

## What it supports

- Track layout with custom ordering (inputs + buses + main), banked 10-wide for Console 1
- Track state mirroring: name/color, fader, mute, solo, pan, selection
- Sends mode: selecting a Bus master temporarily maps mute/pan to the chosen bus send
- Metering: Console 1 active meter requests → Mixing Station `metering2` (hardware-verified)
- Stability features: reconnect + init buffering + batching to avoid WS/SysEx spam

Note: Bus master solo is intentionally ignored (both directions), to avoid surprising “solo the whole bus” behavior.

## Building the desktop app

Build a standalone app for your platform with the Tauri CLI:

1. Install deps:

   `npm install`

2. Build for your platform:

   `npm run tauri build`

Tauri writes platform-native bundles (`.app`/`.dmg` on macOS, `.exe`/`.msi` on Windows) under
`src-tauri/target/release/bundle/`. See the [Tauri distribution docs](https://tauri.app/distribute/)
for the exact artifact set on your platform.

By default `npm run tauri build` only targets your machine's own architecture — on an Apple
Silicon Mac that's an arm64-only bundle that won't run on an Intel Mac. To build a different Mac
target yourself:

- **Apple Silicon only** (arm64):

  `rustup target add aarch64-apple-darwin`
  `npm run tauri build -- --target aarch64-apple-darwin`

- **Intel only** (x86_64):

  `rustup target add x86_64-apple-darwin`
  `npm run tauri build -- --target x86_64-apple-darwin`

- **Universal** (arm64 + x86_64 in one `.app`/`.dmg`, runs on either Mac, larger download):

  `rustup target add aarch64-apple-darwin x86_64-apple-darwin`
  `npm run tauri build -- --target universal-apple-darwin`

### Which release download do I need?

The [`build.yml`](.github/workflows/build.yml) GitHub Actions release workflow builds all 3 Mac
variants above, plus Windows. Tauri names each `.dmg` by architecture automatically, so the
[releases page](https://github.com/strejda603/softube-ms-bridge-public/releases/latest) lists
them distinguishably — pick by filename:

| Filename contains | Platform |
|---|---|
| `_aarch64.dmg` | macOS, Apple Silicon (M1/M2/M3/M4 — most Macs sold since late 2020) |
| `_x64.dmg` | macOS, Intel |
| `_universal.dmg` | macOS, either — pick this if unsure, at the cost of a larger download |
| `_x64-setup.exe` / `_x64_en-US.msi` | Windows installer |
| `_x64-portable.exe` | Windows, no install/admin rights needed |

Unsure which Mac you have: Apple menu → About This Mac — "Apple M-something" is Apple Silicon
(`aarch64`), "Intel" is Intel (`x64`).

## Localization

The GUI is translatable — English (`src/locales/en.json`) and Czech (`src/locales/cs.json`) ship
today. A gear icon in the topbar opens a settings popover with the language selector; switching it
takes effect immediately — no restart needed — and the choice is remembered (via `localStorage`)
for next launch. First launch (before any choice is saved) defaults to English; use `--lang <code>`
(see [Command-line arguments](#command-line-arguments)) to override it for one session without
changing the saved preference.

To add a language:

1. Copy `src/locales/en.json` to `src/locales/<code>.json` (e.g. `de.json`) and translate the
   values — keep the keys and any `{placeholder}` tokens exactly as-is. Set `meta.localeName`
   to how the language should read in its own selector entry (e.g. `"Deutsch"`, not `"German"`).
2. Register the new locale in `src/lib/i18n.svelte.ts`'s `locales` map.
3. The new locale then shows up in the settings popover's language selector automatically.

## Update check

The same settings popover (gear icon) checks this repo's public mirror
([`strejda603/softube-ms-bridge-public`](https://github.com/strejda603/softube-ms-bridge-public))
for a newer release — silently on launch, or on demand via the "Check for Updates" button. If a
newer version is published there, a dismissible pill offers a direct download link (matched to
your platform by file extension — `.dmg` on macOS, `.msi`/`.exe` on Windows). Nothing is
downloaded or installed automatically; the download link opens in your system's default browser,
never inside the app itself.

The bridge's own console/log output is technical/debug text, not user-facing UI, and is
intentionally out of scope — it stays English-only, same as most server/daemon logs.

## Track layout (banks + ordering)

The desktop editor shows each input and bus with its name from the mixer, and reads the names
and counts from the connected mixer by itself (when it
opens, on tab switches, and when Mixing Station or the URL changes). **Read from mixer** does the
same on demand. While Mixing Station is unreachable, the last known names and counts are kept.

Console 1 Fader Mk III has 10 faders, so the bridge builds 10-wide banks.

- Input banks: based on `inputTrackOrder` (supports stereo groups).
- Bus banks: based on `busTrackOrder` (supports stereo groups).
- Main: placed only once (10th fader on the last bus bank).

Stereo groups are expressed as `[left, right]` pairs inside the order arrays. For these grouped stereo tracks:

- Pan is locked (Console 1 pan changes are ignored)
- Displayed pan is forced to center

Edit these in the GUI's **Track Layout** tab (drag-and-drop reordering + stereo linking), or
directly in `bridge-config.json`:

- `inputTrackOrder`
- `busTrackOrder`

Channel ranges are auto-detected from Mixing Station on connect (via `/console/information`),
falling back to these defaults if unavailable:

- Inputs: `ch.0 .. ch.31` (32 inputs)
- Buses: `ch.48 .. ch.63` (16 buses)
- Main stereo: `ch.70 + ch.71`

## Sends

Console 1 exposes 6 send slots, while Mixing Station can have up to 16 bus sends.

### Send slot mapping

Edit `c1SendToMsBusNumber` in `bridge-config.json`, or the GUI's **Sends & Colors** tab:

- It maps Console 1 send slots (1..6) to Mixing Station bus numbers (1..16)
- Example: `Send4 → Bus7`, `Send5 → Bus9`, `Send6 → Bus13`

This mapping controls how Console 1 `send1..send6` and `send1On..send6On` are written to Mixing Station:

- `ch.<input>.mix.sends.<msSendIndex>.lvl`
- `ch.<input>.mix.sends.<msSendIndex>.on`

### Sends mode (selection-driven)

The bridge also implements a special “sends mode”, latched by selection:

- Select a Bus master → enters sends mode for that bus (active send index)
- Select Main → exits sends mode back to standard behavior

In sends mode, for input tracks only:

- Console 1 `mute` controls `mix.sends.<active>.on` (inverted semantics)
- Console 1 `pan` controls `mix.sends.<active>.pan`
- Volume is NOT remapped (still controls channel `mix.lvl`), so you need to press `send1..send6` button to control it!

When the mode changes, the bridge logs it:

- `[Mode] SENDS active (msSendIndex=…, bus=…)`
- `[Mode] STANDARD active`

## Console 1 versions

Two generations of Console 1 software are supported. The bridge detects which one it is talking to;
there is nothing to configure.

| | 2.6.48 and newer | Older |
|---|---|---|
| MIDI port | `Softube OSD DAW` (virtual, from On-Screen Display) | `Console 1 Fader Mk III DAW` |
| Handshake | DAW protocol 1.3 | DAW protocol 1.2 |
| Meter request | `activeTracks` | `activeMeters` |
| Meter values | 14-bit MIDI CC | `meter` field in `trackBatch` SysEx |
| Verified on hardware | yes, with 2.6.48 | with the earlier bridge release; not re-tested with this one |

- The virtual port is preferred whenever it exists; the Fader's own port is the fallback.
- If a handshake is denied, the other protocol version is tried once.
- The meter style follows the request Console 1 sends.
- The bridge rescans the ports every second, so it reconnects and resends its state after
  On-Screen Display is restarted or the Fader is replugged. No bridge restart needed.

## Metering

Console 1 lists the tracks it wants metered, the bridge reads their levels through Mixing Station
`metering2` and sends them back the way that Console 1 version expects (see below).
It converts dB values into Console 1’s expected 0..1 peak-like meter value.

## Bridge lifecycle (GUI mode)

When run via the GUI, the bridge runs as an in-process background task started when the app
launches and stays alive (holding the Console 1 Fader MIDI connection) for the life of the app —
it doesn't restart on every Start/Stop. Start/Stop instead toggle between two states:

- **Standby**: Console 1 Fader connected, no Mixing Station connection.
- **Running**: full bridging active.

This edition has no hardware Status Bank or physical Start/Stop trigger on the Console 1
Fader — Start/Stop is GUI-only, via the topbar buttons. The GUI's topbar shows 2 status
dots (Mixing Station, Console 1 On-Screen Display), green when present and red when not,
updating live roughly every 2 seconds.

## Shutdown behavior

On closing the GUI window, or on Ctrl+C (SIGINT) or `SIGTERM` (a plain `kill <pid>`) in either
binary:

- Sends a Console 1 `RESET`
- Deactivates all tracks on Console 1
- Closes MIDI ports and the WebSocket

`SIGTERM` handling is macOS/Linux-only — Windows has no equivalent signal a process can trap, so
`kill`-style termination there still ends the process immediately.

## Troubleshooting

- “MIDI port not found”:
  - The bridge looks for `Softube OSD DAW` first, then `Console 1 Fader Mk III DAW`.
  - With Console 1 2.6.48 or newer, On-Screen Display must be running with virtual MIDI enabled;
    the Fader's own port denies the handshake.
  - If your system reports a different name, adjust `DEFAULT_PREFERRED_PORT_NAMES` in
    [`crates/bridge-core/src/midi_io.rs`](crates/bridge-core/src/midi_io.rs).

- WebSocket won’t connect:
  - Verify Mixing Station WebSocket API is enabled.
  - Check `mixingStationWsUrl` in `bridge-config.json` (or the GUI's Connection tab) and
    network/firewall settings.

- Can’t exit sends mode:
  - Main is only placed once (10th fader on the last bus bank). Select Main to return to standard mode.

- Need more visibility:
  - Set `logJson: true` in `bridge-config.json` (or toggle it in the GUI's Connection tab) to log
    WS/MIDI JSON payloads. There's currently no separate metering-only debug log level — it's
    covered by the same `logJson` toggle.

- A topbar status dot (Mixing Station/Console 1 On-Screen Display) never turns green
  despite the app being present:
  - The match string is in `compute_status` in
    [`crates/bridge-core/src/status_monitor.rs`](crates/bridge-core/src/status_monitor.rs) (not
    `src-tauri/src/status_gather.rs`, which only collects the raw process names —
    `status_monitor.rs` is what actually matches them) and likely doesn't match what your system
    actually reports. Check the exact process command line, then adjust the corresponding match
    string there:
    - **macOS**: `ps -Ao args= | grep -i <app name>`.
    - **Windows** (PowerShell): `Get-CimInstance Win32_Process | Where-Object CommandLine -like
      "*<app name>*" | Select-Object CommandLine`.

## Support

If this bridge saves you from buying dedicated hardware, consider supporting continued
development on [Ko-fi](https://ko-fi.com/strejda603).

[![ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/K3N223V22V)
