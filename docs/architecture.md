# Architecture

## Crates

Dependencies point from left to right, never back.

```
eq-gui ──┬─► eq-audio ──► eq-bridge ──► eq-core
         ├─► eq-voice ────────────────► eq-core
         └─► eq-core
```

| Crate | Purpose | Platform |
| --- | --- | --- |
| [eq-core](../crates/eq-core/src/lib.rs) | Filters, dynamic filters, limiter, presets, the text format of APO, measuring of game sound | Any |
| [eq-audio](../crates/eq-audio/src/lib.rs) | WASAPI, the settings files of Equalizer APO, the microphone thread, volumes of programs | Mostly `cfg(windows)` |
| [eq-bridge](../crates/eq-bridge/src/lib.rs) | The VST2 plugin DLL that Equalizer APO loads inside `audiodg.exe`, and the shared memory protocol | Only the shared memory needs Windows |
| [eq-voice](../crates/eq-voice/src/lib.rs) | Noise removal, telling voices apart, tone and volume. Has its own SIMD neural network inference | Any |
| [eq-gui](../crates/eq-gui/src/main.rs) | The egui window, the tray, saving the session. The executable is `amber-eq` | On Linux with a demo backend |

`eq-bridge` is both a DLL (`cdylib`) and a library (`rlib`) that `eq-audio` uses. [build.rs](../crates/eq-gui/build.rs) puts the built DLL into `amber-eq.exe`, together with the icon and name that Windows shows in the taskbar menu and in Explorer. Both are defined in [logo.rs](../crates/eq-gui/src/logo.rs). The icon of the executable is always the default logo (`Logo::Gem`).

## The path of the sound

**Output, default (APO).** The app doesn't touch the audio. It writes the settings to `rust-eq.txt`, and Equalizer APO applies them inside the Windows audio engine, in this order:

1. Dynamic points (plugin, judging by the level of the original sound)
2. Output gain and normal filters (Equalizer APO)
3. Boosting quiet sounds and the limiter (plugin, only when turned on)

**Output, relaying (Relay).** `Engine` captures the default output, processes it with `eq_core::Processor` and plays it on another device. It doesn't need Equalizer APO but adds a delay.

**Microphone.** The plugin inside `audiodg.exe` passes the samples through shared memory, and `MicEngine` in the app processes them with `VoiceFilter` and returns them. Without the app, the original sound passes through.

## Threads

| Thread | Where | What it does |
| --- | --- | --- |
| UI | eq-gui `App::show` | The only owner of the state. Runs once per frame |
| `eq-tray` | [tray.rs](../crates/eq-gui/src/tray.rs) | The tray icon. Wakes the UI every 0.5 s while the window is hidden |
| `eq-mic` | [mic/service.rs](../crates/eq-audio/src/mic/service.rs) | Waits for the plugin and wakes the four workers, one for each possible stream of the microphone, which run the filters |
| `eq-mixer` | [mixer.rs](../crates/eq-audio/src/mixer.rs) | Reads and changes the volumes of programs |
| `eq-keys` | [keys.rs](../crates/eq-audio/src/keys.rs) | Owns the keys that work in all programs, mutes the microphone and looks every 0.5 s whether it is muted |
| `eq-audio` | [engine.rs](../crates/eq-audio/src/engine.rs) | Captures the output for the spectrum, or relays it |
| `eq-devices` | [engine.rs](../crates/eq-audio/src/engine.rs) | Looks for devices every second |
| `eq-record`, `eq-program`, `eq-player` | [sync.rs](../crates/eq-audio/src/sync.rs) (`Task`) | Record the microphone or a program, and play sounds of the app. They only exist meanwhile |
| `eq-install` | [installer.rs](../crates/eq-audio/src/installer.rs) | Downloads and runs the installer of Equalizer APO. Only exists meanwhile |
| `eq-update` | [updates.rs](../crates/eq-gui/src/updates.rs) | Downloads and checks a new version of the app. Only exists meanwhile |
| Voice helper | [helper.rs](../crates/eq-voice/src/helper.rs) | Work that would block the audio thread, such as preparing an enrollment or comparing voices |

The real-time path (`Processor::process`, `process` in the plugin, `VoiceProcessor::process`) never waits for another thread and never reads or writes files.

## The window

- [model.rs](../crates/eq-gui/src/model.rs): state and rules without a UI. `Session` holds every saved setting. Undo only covers a `Snapshot` (profile and preset). [outputs.rs](../crates/eq-gui/src/outputs.rs) keeps the sounds of the devices.
- [backend.rs](../crates/eq-gui/src/backend.rs): the `Backend` trait between the UI and the system. The real one is `backend/system.rs`; `backend/demo.rs` is for tests and Linux.
- [app.rs](../crates/eq-gui/src/app.rs) and `app/`: `App`, which connects the two. Each file holds the part of `impl App` for one topic.
- `ui/`: only draws. It takes the state as a `View` and returns an `Action`, which `app/` carries out. Layout and motion are described in [design.md](development/design.md).

The order of a frame in `App::show`:

1. Commands from the tray and its menu, devices and their state, closing of the window
2. The sound for the current device, games, volumes of programs, updates of recordings, checks and measurements
3. `draw`, if the window is visible
4. `leave_page`, then `settle` (completes an undo step and saves)
5. `sync_audio`: compares `wanted()`, the state that the session asks for, with `Applied`, what was applied last, and applies only what differs

UI code only has to change values in `session`. Don't call the audio directly; `sync_audio` takes care of it.

`draw` draws the page, the bottom bar, dialogs and toasts, in this order. The order matters because glass shows what was drawn before it.

While the window is hidden, everything except `draw` runs. Never put work into `draw` that has to go on without a window.

## Files and environment variables

| Location | Contents |
| --- | --- |
| `%APPDATA%\rust-eq\session.json` | `Session` |
| `%APPDATA%\rust-eq\presets.json` | The user's presets |
| `%APPDATA%\rust-eq\sounds` | `mute.wav` and `unmute.wav`, if the user has made sounds for the mute key |
| `%ProgramData%\rust-eq\eq-bridge-<hash>.dll` | The plugin. A loaded DLL is locked, so new contents get a new name |
| `%TEMP%\rust-eq-setup` | The installer of Equalizer APO while it is used |
| `rust-eq.txt` in the config folder of Equalizer APO | The only APO file that the app owns |
| `config.txt` in the same folder | Only gets the line `Include: rust-eq.txt`. Backed up as `config.txt.rust-eq.bak` before the first change |

| Environment variable | Purpose |
| --- | --- |
| `RUST_EQ_DATA` | Another settings folder, and an instance separate from the installed app |
| `RUST_EQ_APO_CONFIG` | Another config folder for APO. Required for tests, to leave the real settings alone |
| `RUST_EQ_BRIDGE` | Path of the plugin DLL to put into the exe at build time |
| `RUST_EQ_RELEASES` | At build time: a folder to take new versions from, [for trying out updates](features/background.md#installing-one) |
| `RUST_EQ_PLUGIN`, `RUST_EQ_BRIDGE_TEST` | For hardware tests. Set by `windows-hardware-test.sh` |

Stay compatible with saved JSON. New fields need `#[serde(default)]`, and a file that couldn't be read is never overwritten ([storage.rs](../crates/eq-core/src/storage.rs), `Model::unread`).
