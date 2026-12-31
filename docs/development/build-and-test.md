# Building and testing

Development happens in WSL, cross-building for Windows. Windows needs the Visual Studio C++ tools and the Windows SDK.

## Commands

| Purpose | Command |
| --- | --- |
| Format | `cargo fmt` |
| Lint for Linux | `cargo clippy --workspace --all-targets -- -D warnings` |
| Test on Linux | `cargo test --workspace` |
| Lint for Windows | `scripts/windows-cargo.sh clippy -p eq-gui -p eq-audio -p eq-bridge --all-targets -- -D warnings` |
| Release file | `scripts/build-windows.sh` (`dist/amber-eq.exe`). Publishing is in [releases.md](releases.md) |
| Test run | `scripts/windows-dev-run.sh [--fresh]` |
| Screenshot | `scripts/windows-shot.sh NAME "ACTIONS"` |
| Draw without a window | `cargo test -p eq-gui pictures::pictures -- --ignored` ([how](#drawing-without-a-window)) |
| Hardware test | `scripts/windows-hardware-test.sh TEST` |

`eq-audio`, `tray.rs`, `platform.rs`, `platform/` and `backend/system.rs` are mostly `cfg(windows)`. If only the Linux checks passed, this code wasn't even compiled. After changing it, run the Windows checks too.

The Linux and Windows builds have separate target folders (`target`, `target/windows`), so they can run at the same time.

`build-windows.sh` builds the plugin first and puts it into the exe. `windows-cargo.sh build -p eq-gui` alone makes an exe without the plugin, where the microphone, dynamic points and boosting quiet sounds don't work.

## When a change is done

1. `cargo fmt`, clippy on Linux and the tests of the crates involved pass.
2. If you changed Windows-only code, clippy for Windows and the related hardware tests pass.
3. If you changed the screen, you looked at it at the default and the smallest size.
4. If you changed the tray or quitting, you also tested **with the window hidden**. A hidden window isn't drawn and behaves differently.
5. If you only tidied up `eq-voice`, its output is the same bit for bit (below).
6. Whatever you couldn't verify, you say so.

## Kinds of tests

- **Unit tests:** `mod tests` in each file.
- **UI tests:** [app/tests.rs](../../crates/eq-gui/src/app/tests.rs) has the tools, `app/tests/` a file for each topic. They drive the whole `App` with `egui_kittest` and check in the `Log` of `DemoBackend` what was asked of the system. Add a test here when the behavior of the screen changes. Motion is in [tests/motion.rs](../../crates/eq-gui/src/app/tests/motion.rs), glass in [tests/glass.rs](../../crates/eq-gui/src/app/tests/glass.rs), languages in [tests/language.rs](../../crates/eq-gui/src/app/tests/language.rs). The glass tests are skipped without EGL.
- **Hardware tests:** the tests of `eq-audio` marked `#[ignore]`. They use devices or play quiet sounds, so run only the ones you need, by name.

| Hardware test | What it checks |
| --- | --- |
| `plugin_exchanges` | The microphone exchange between the real DLL and the app. Uses no audio device |
| `measures_gaps` | How often the microphone breaks up with the real networks. 10 seconds, or `RUST_EQ_SECONDS` |
| `the_volume_of_a_program` | Changing the volume of a program |
| `only_the_sound_of` | Recording the sound of a single program |
| `the_microphone_is_muted` | Muting the default microphone for a moment, also with the key |
| `the_official_installer` | Downloading Equalizer APO and its checksum. Uses the internet, installs nothing |
| `github_knows` (in `eq-gui`) | Reading the number of the latest release. Uses the internet |
| `the_latest_version_can_be_installed` (in `eq-gui`) | Whether the app accepts the file and signature of the latest release. Uses the internet. Run it [after each release](releases.md#steps) |
| `a_version_can_be_downloaded` (in `eq-gui`) | Downloading v3 (47 MB) from GitHub. Uses the internet |
| `relay_applies_the_curve` | Relaying. Needs two output devices |

## Looking at the screen

`windows-dev-run.sh` runs the app in `%TEMP%\rust-eq-dev` with its own settings and a fake APO folder, so the user's settings stay untouched. `windows-shot.sh` only operates and captures this instance, and it doesn't move the user's cursor.

```sh
scripts/windows-shot.sh volume "click 777 1110; wait 900"
scripts/windows-shot.sh small "click 735 900; wait 900" -Width 1492 -Height 1016
```

- Actions: `move`, `click`, `rclick`, `dbl`, `drag`, `wheel`, `key`, `text`, `focus`, `wait`. See [windows-shot.ps1](../../scripts/windows-shot.ps1).
- Coordinates are physical pixels inside the window and depend on the scale of the display. The examples are for 150%, where `1492x1016` is the smallest window.
- The tabs are 60 pixels above the bottom of the window. The middle tab (Mic) is in the center, and the tabs are 108 pixels apart.
- The pictures include the frame. At this scale, subtract (11, 45) from a position in the picture to get the position to click.

On Linux, `cargo run -p eq-gui` shows the window with a demo backend.

### Drawing without a window

[tests/pictures.rs](../../crates/eq-gui/src/app/tests/pictures.rs) saves the screen as PNG files on Linux without opening a window. Glass is drawn with the real shader. Use it while the user is at the computer, or for states that are hard to reach, such as errors and measurements. It needs libEGL.

```sh
RUST_EQ_SHOTS=/tmp/shots RUST_EQ_SYSTEM=apo,long,english RUST_EQ_SIZE=980x640 \
RUST_EQ_SCRIPT="run 60; shot sound; click Volume; run 4; shot turning; run 60; shot volume" \
    cargo test -p eq-gui pictures::pictures -- --ignored
```

- Actions: `page NAME`, `click NAME`, `hover NAME`, `focus NAME`, `preset NAME`, `menu NAME` (right click), `menu preset NAME`, `move`, `press`, `release`, `drag`, `double` (positions), `wheel`, `key`, `text`, `say TITLE/DETAIL` (shows a message, a problem if it starts with `!`), `gone` (the pointer leaves), `close` (closes the window), `tray` (opens the menu of the tray), `run FRAMES`, `wait MILLISECONDS`, `shot NAME`. Names are what a screen reader reads, in the language of the screen. Only `page` always takes the Korean names: `소리`, `음량`, `마이크`, `게임`, `설정`.
- `run 60` is enough for all motion to end. Shorter runs show the middle of a transition.
- `RUST_EQ_SYSTEM` lists states of the system, separated by commas: `apo` (Equalizer APO is active), `missing` (not installed; with `downloading` or `choosing`, that is what 'Install' leads to), `broken` (an error), `muted` (the microphone is muted), `long` (long device names), `english` (in English instead of Korean), `many` (ten output devices), `empty` (no program makes a sound), `call` (during a call), `game` (a game is running), `update` (there is a new version, which shows after `run 700`; with `fetching` or `unfetched`, that is what 'Update' leads to).
- `RUST_EQ_SCALE` is the scale, 1.5 by default.
- `time_for_a_frame` in the same file measures the time to compute a frame. Run it with `--release`.

The picture in the README (`docs/images`) is made this way too. After a visible change, redraw it with `CHROME=/path/to/chrome scripts/render-screenshots.sh`.

The graphics driver and the window frame differ from Windows. In the end, check a real window as well.

## Checking eq-voice

For changes that must not affect the quality, compare the fingerprints from before and after, on the same computer.

```sh
cargo run --release -p eq-voice --example fingerprint
```

`--example speed` measures the speed. For changes that affect the quality, compare scores with [eval](../../crates/eq-voice/eval): `fetch.sh` downloads the recordings (about 12 GB, some of them licensed for evaluation only), `make_scenes.py` makes the scenes, `--example enhance` processes them and `measure.py` scores them. Never add the recordings or results to the repository. Together they can exceed 100 GB, so delete them afterwards.
