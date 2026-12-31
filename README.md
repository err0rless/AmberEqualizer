<div align="center">

<img src="crates/eq-gui/assets/logo/gem-large.svg" width="128" alt="AmberEQ logo">

# AmberEQ

**Removes noise from your microphone. Shapes the sound of your games and music.**

A free Windows app that cleans up your voice for Discord and in-game chat.<br>
It runs on your PC, without a virtual audio cable or an account.

[Noise removal](#noise-removal) · [Equalizer and volume](#equalizer-and-volume) · [Getting started](#getting-started) · [How it works](#how-it-works) · [Building](#building)

<img src="docs/images/microphone.png" alt="The Microphone page while it removes noise">

</div>

## Noise removal

Keyboard, mouse clicks, fans, room echo: others hear you, not your room.

| | Close to the clean voice<br>(PESQ) | Overall quality<br>(DNSMOS) | With keyboard noise<br>(PESQ) |
| --- | :---: | :---: | :---: |
| No processing | 1.33 | 1.87 | 1.17 |
| RNNoise | 1.44 | 2.89 | 1.63 |
| Krisp VIVA Pro v1 | 1.56 | 2.75 | 1.73 |
| **AmberEQ, light (default)** | **1.61** | **3.03** | **1.85** |
| **AmberEQ, best quality** | **1.67** | **3.06** | **1.95** |

Average of 188 noisy English recordings. Higher is better.

- **Every app gets the clean voice.** Keep your usual microphone selected in Discord and games. There is no extra device to choose.
- **Blocks other voices.** Enroll your voice once, and people near you are blocked while you are quiet. It can't separate voices that speak at the same time.
- **Evens out your voice.** Corrects a muffled or thin tone and keeps your volume steady.
- **One key to mute.** The Pause key mutes your microphone in all apps, even while you play, and a short sound confirms it. You can choose another key, and record your own sound.
- **Light or best quality.** The light mode uses about a third of the CPU for noise removal and sounds nearly the same.
- **Lets you hear the result.** A 5-second test checks volume and noise, then plays what others hear.
- **Stays on your PC.** The app sends no data about you or your sound, and recordings are never written to a file, except a sound you record for the mute key. It only goes online to download Equalizer APO when you press **Install**, and once a day to read the number of the latest version from GitHub, which you can turn off. If you enroll your voice, a voice print is stored on your PC until you delete it.

Processing adds about 40 ms on a 48 kHz microphone.

<details>
<summary><b>How this was measured</b></summary>

- The recordings are speech from FLEURS mixed with noise from MS-SNSD, rebuilt from the file list of the [Hamsa Safi benchmark](https://github.com/hamsa-ai/hamsa-safi-v1-fast). Its published scores (CC BY 4.0) are used for RNNoise and Krisp. The scores without processing and with AmberEQ were measured for this project in December 2026.
- Krisp was tested by Hamsa with the models of its developer kit, of which the better one is shown. The noise suppression inside Discord may differ.
- AmberEQ isn't best at everything. Hamsa's own model scored higher (1.74 and 3.11), and Krisp was slightly better with a neighbor talking (1.50 against 1.43 and 1.47).
- These are computed scores. Nobody rated the recordings by ear.

The networks are [DPDFNet](https://github.com/ceva-ip/DPDFNet) by Ceva, run by an inference engine written in Rust for this app. See [Credits and licenses](#credits-and-licenses).

</details>

## Equalizer and volume

- **Equalizer:** Drag points on a curve to shape the sound. Points can react to loudness, such as lowering the bass only while something explodes. 17 presets are built in, 5 for games and 12 for music.
- **Automatic switching:** Start a game and your sound switches to its preset. Close it and your sound is back. Overwatch and PUBG are listed from the start, and you can add others or leave some out.
- **Measuring a game:** Records the game while you run and shoot, and suggests a preset that brings out footsteps.
- **Volume for each app:** Remembers volumes for each game, and lowers the apps you choose during calls.
- **Headphone correction:** Pick your model from 6,032 headphones and earphones measured by the community, and its uneven sound is corrected under every preset.
- **A sound for each device:** Headphones and speakers can have different settings.
- **Import and export:** Reads and writes the text format of Equalizer APO, including `ParametricEQ.txt` from AutoEq.

The app speaks English and Korean.

AmberEQ doesn't open game processes or read their memory. Whether a game's publisher allows tools like this is something you have to check yourself.

## Getting started

**You need**

- Windows 10 or 11. Measuring a game needs Windows 10 version 2004 or later.
- [Equalizer APO](https://sourceforge.net/projects/equalizerapo/), which is free. The app can install it for you.

**Steps**

1. Download `amber-eq.exe` from the [latest release](https://github.com/err0rless/AmberEqualizer/releases/latest), or [build](#building) it yourself.
2. Put it in a folder where it can stay, and run it. It is a single file with no installer. It isn't signed, so Windows may show a warning. If you want to run it anyway, choose **More info**, then **Run anyway**.
3. Press **Install** to get Equalizer APO. When its list of devices opens, check your output device and microphone. Restart your PC if you are asked to.
4. Turn on noise removal on the **Mic** page, and turn off noise suppression in Discord. Using both can blur your voice.
5. Pick a preset on the **Sound** page. If nothing changes, go to **Settings** and press **Check**.

The app tells you on the **Settings** page when there is a new version. From 1.0.6 on, it installs it with one click. To get there from an older one (v1 to v5), quit the app and replace the file yourself.

You can also try the equalizer without Equalizer APO by relaying the sound. This needs two output devices and adds a slight delay.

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

The folders are called `rust-eq`, a name from before the app became AmberEQ.

</details>

## Building

The Windows program is built from WSL. You need Rust 1.89 or later in WSL, and the Visual Studio C++ tools and the Windows SDK on Windows.

```sh
rustup target add x86_64-pc-windows-msvc
scripts/build-windows.sh              # dist/amber-eq.exe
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

[AGENTS.md](AGENTS.md) is the map of the developer documentation, [docs/architecture.md](docs/architecture.md) explains the structure, and [docs/known-issues.md](docs/known-issues.md) lists limits and what hasn't been verified yet.

## Credits and licenses

AmberEQ is released under the [MIT License](LICENSE). It includes work by others, which keeps its own license:

| Used for | Source | License |
| --- | --- | --- |
| Noise removal | [DPDFNet](https://github.com/ceva-ip/DPDFNet) by Ceva | Apache 2.0 |
| Separating your voice | [VoxLock Attunz](https://huggingface.co/KTrox/VoxLock-Attunz) | Apache 2.0 |
| Telling voices apart | [ECAPA-TDNN](https://huggingface.co/Wespeaker/wespeaker-ecapa-tdnn512-LM) by WeSpeaker | CC BY 4.0 |
| Music presets | [Webamp](https://github.com/captbaritone/webamp), [EasyEffects-Presets](https://github.com/JackHack96/EasyEffects-Presets) | MIT |
| Headphone correction | [AutoEq](https://github.com/jaakkopasanen/AutoEq) | MIT |
| Game presets | [Fone FPS](https://github.com/unkdevv/fone-fps), [Sound Deck](https://github.com/Pnipper/sound-deck) | MIT |
| Font | [Pretendard](https://github.com/orioncactus/pretendard) | SIL OFL 1.1 |

Each release comes with `THIRD-PARTY-LICENSES.txt`, the licenses of the Rust libraries in the app.

[crates/eq-voice/models/README.md](crates/eq-voice/models/README.md) describes how the networks were converted. The source of each preset is listed in [docs/features/equalizer.md](docs/features/equalizer.md#sources-of-the-built-in-presets).

AmberEQ is a personal project and is not affiliated with Equalizer APO, Blizzard Entertainment, KRAFTON or Discord.
