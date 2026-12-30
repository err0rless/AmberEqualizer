<div align="center">

<img src="crates/eq-gui/assets/logo/gem-large.svg" width="128" alt="AmberEQ logo">

# AmberEQ

**A Windows equalizer for games and music**

Start a game and your sound switches to its preset. Close it and your sound is back.<br>
Per-app volume and microphone noise removal come in the same app.

[Features](#features) · [Getting started](#getting-started) · [How it works](#how-it-works) · [Building](#building) · [Development](#development)

<img src="docs/images/sound.png" alt="The Sound page with the curve and points of the Footsteps preset">

</div>

## Features

| Page | What it does |
| --- | --- |
| **Sound** | Up to 20 points, points that react to loudness, 17 built-in presets |
| **Games** | Automatic presets for each game, presets suggested from the game's own sound |
| **Volume** | Windows volume and devices, volume for each app, lowering apps during calls |
| **Microphone** | Noise removal, blocking other voices, tone and volume correction |

The app speaks English and Korean. It follows Windows until you choose a language in the settings.

### Equalizer

Drag the points on the curve to shape the sound.

- **Points that react to loudness:** Lower the bass only while something explodes and leave it alone otherwise. It works the other way around too, boosting only what is quiet.
- **Boost quiet sounds:** Makes footsteps and other quiet sounds louder and leaves loud ones as they are.
- **Presets:** 5 for games and 12 for music, with values taken from openly licensed projects and from Winamp. None of them is tuned by the makers of a game.
- **A sound for each device:** Headphones and speakers can have different settings.
- **Import and export:** Reads and writes the text format of Equalizer APO, including `ParametricEQ.txt` from AutoEq.

### Games

<img src="docs/images/games.png" alt="The Games page with a preset for each game">

- **Automatic switching:** Games are recognized by the file name of the running program. Overwatch and PUBG are listed from the start, and you can add others.
- **Measuring:** Follow the beeps to stand still, run and shoot. After about 30 seconds, the app suggests a preset that brings out footsteps. If it can't tell footsteps from gunshots, it says why and suggests nothing.

AmberEQ doesn't open game processes or read their memory. Whether a game's publisher allows tools like this is something you have to check yourself.

### Volume

<img src="docs/images/volume.png" alt="The Volume page with the Windows volume, devices and programs">

- **Windows volume and devices:** Change the main volume, the output device and the input device. Click a percentage to type a number.
- **Remembered for each game:** Volumes you change during a game are kept for that game. Your usual volumes return when it closes.
- **Lower during calls:** Lowers the apps you choose to 40% while Discord or KakaoTalk uses the microphone.

### Microphone

<img src="docs/images/microphone.png" alt="The Microphone page with noise removal and tone">

- **Noise removal:** Neural networks remove keyboard, mouse and fan noise, and echo.
- **Block other voices:** Enroll your voice once to block people near you.
- **Tone and volume:** Fixes a muffled or thin sound and keeps your voice at a similar volume.
- **Microphone test:** Records for 5 seconds, checks volume and noise, and plays what others hear.

You don't need a virtual audio cable. Keep your usual microphone selected in Discord and games. Processing adds about 40 ms on a 48 kHz microphone.

> [!NOTE]
> All audio is processed on your PC. The app has no code that sends data over the network, and recordings from your microphone are never written to a file. If you enroll your voice, a voice print is stored on your PC until you delete it.

## Getting started

**You need**

- Windows 10 or 11. Measuring a game needs Windows 10 version 2004 or later.
- [Equalizer APO](https://sourceforge.net/projects/equalizerapo/), which is free.

**Steps**

1. [Build](#building) `rust-eq.exe`. There are no prebuilt downloads yet.
2. Run `rust-eq.exe`. It is a single file with no installer.
3. Follow the app to install Equalizer APO, and check your output device and microphone in its list. Restart your PC if you are asked to.
4. Pick a preset. If nothing changes, go to **Settings** and press **Check**.

You can also try it without Equalizer APO by relaying the sound. This needs two output devices and adds a slight delay.

> [!IMPORTANT]
> The equalizer keeps working with its last settings after you quit the app. To get your original sound back, turn the equalizer off before quitting. Microphone processing only works while the app is running.

## How it works

```mermaid
flowchart LR
    game["Games, music"] --> apo["Equalizer APO<br>applies the equalizer"] --> out["Headphones, speakers"]
    mic["Microphone"] --> dll["Equalizer APO<br>with the AmberEQ plugin"] --> call["Discord, games"]
    app["AmberEQ"] -. "settings file" .-> apo
    dll <-. "shared memory" .-> app
```

- **Output:** The app only writes a settings file. Equalizer APO does the processing inside the Windows audio engine, which adds no delay.
- **Microphone:** The plugin hands the sound to the app and gets the processed sound back. If the app isn't running, your microphone passes through unchanged.

<details>
<summary><b>Files the app creates</b></summary>

| Location | Contents |
| --- | --- |
| `%APPDATA%\rust-eq` | Settings and your presets |
| `%ProgramData%\rust-eq` | The plugin DLL |
| `rust-eq.txt` in the config folder of Equalizer APO | The sound in use |
| `config.txt` in the same folder | Gets `Include: rust-eq.txt` as its first line. A backup is saved as `config.txt.rust-eq.bak` before the first change |

The program and its folders are called `rust-eq`, a name from before the app became AmberEQ.

</details>

## Building

The Windows program is built from WSL. You need Rust 1.89 or later in WSL, and the Visual Studio C++ tools and the Windows SDK on Windows.

```sh
rustup target add x86_64-pc-windows-msvc
scripts/build-windows.sh              # dist/rust-eq.exe
```

To test:

```sh
cargo test --workspace                # tests that need no audio device
scripts/windows-dev-run.sh --fresh    # runs the app apart from your own settings
```

## Project layout

| Crate | Purpose |
| --- | --- |
| [`eq-core`](crates/eq-core) | Filters, limiter, presets, the text format of Equalizer APO, analysis of game sound |
| [`eq-audio`](crates/eq-audio) | WASAPI, the setup of Equalizer APO, volumes and devices |
| [`eq-bridge`](crates/eq-bridge) | The plugin DLL that Equalizer APO loads |
| [`eq-voice`](crates/eq-voice) | Noise removal, telling voices apart, tone and volume, with its own neural network inference |
| [`eq-gui`](crates/eq-gui) | The window, made with [egui](https://github.com/emilk/egui), and the tray icon |

## Development

The developer documentation is in Korean. [AGENTS.md](AGENTS.md) is its map, [docs/architecture.md](docs/architecture.md) explains the structure, and [docs/known-issues.md](docs/known-issues.md) lists limits and what hasn't been verified yet.

## Credits and licenses

AmberEQ is released under the [MIT License](LICENSE). It includes work by others, which keeps its own license:

| Used for | Source | License |
| --- | --- | --- |
| Noise removal | [DPDFNet](https://github.com/ceva-ip/DPDFNet) by Ceva | Apache 2.0 |
| Separating your voice | [VoxLock Attunz](https://huggingface.co/KTrox/VoxLock-Attunz) | Apache 2.0 |
| Telling voices apart | [ECAPA-TDNN](https://huggingface.co/Wespeaker/wespeaker-ecapa-tdnn512-LM) by WeSpeaker | CC BY 4.0 |
| Music presets | [Webamp](https://github.com/captbaritone/webamp), [EasyEffects-Presets](https://github.com/JackHack96/EasyEffects-Presets) | MIT |
| Game presets | [Fone FPS](https://github.com/unkdevv/fone-fps), [Sound Deck](https://github.com/Pnipper/sound-deck) | MIT |
| Font | [Pretendard](https://github.com/orioncactus/pretendard) | SIL OFL 1.1 |

[crates/eq-voice/models/README.md](crates/eq-voice/models/README.md) describes how the networks were converted. The source of each preset is listed in [docs/features/equalizer.md](docs/features/equalizer.md#기본-프리셋의-출처).

AmberEQ is a personal project and is not affiliated with Equalizer APO, Blizzard Entertainment, KRAFTON or Discord.
