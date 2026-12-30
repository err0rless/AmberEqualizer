# AmberEQ

The name on screen is AmberEQ. The executable is `amber-eq.exe`. The repository, the folders and the registry use `rust-eq`. Changing those would lose the user's settings and automatic start.

A Windows app that removes noise from the microphone and equalizes games and music. It is written in Rust with egui, developed in WSL and cross-built for Windows. This file is the map of [docs/](docs). Read only what the task needs.

## Map

| Document | When to read it |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | New here, or changing several crates: the path of the sound, threads, the order of a frame, files, environment variables |
| [docs/known-issues.md](docs/known-issues.md) | Looking into a bug or for something to do: what is unverified and which limits are deliberate |
| **Development** | |
| [docs/development/build-and-test.md](docs/development/build-and-test.md) | Every code change: commands, when a change is done, screenshots, hardware tests |
| [docs/development/conventions.md](docs/development/conventions.md) | Every code change: commits, code, texts on screen, lines not to cross |
| [docs/development/design.md](docs/development/design.md) | Changing the screen: layout, glass, motion, controls |
| [docs/development/recipes.md](docs/development/recipes.md) | Adding or changing a setting, page, preset, filter parameter or the plugin protocol |
| [docs/development/releases.md](docs/development/releases.md) | Making a tag or a release: numbers, files, steps, notes |
| **Features** | |
| [docs/features/microphone.md](docs/features/microphone.md) | Noise removal, blocking other voices, tone and volume, neural network inference, measured quality |
| [docs/features/equalizer.md](docs/features/equalizer.md) | Filters, dynamic points, boosting quiet sounds, presets, import, headphone correction |
| [docs/features/output.md](docs/features/output.md) | The connection to Equalizer APO, relaying, a sound for each device, the plugin DLL, the check |
| [docs/features/games.md](docs/features/games.md) | Switching by game, measuring a game |
| [docs/features/volume.md](docs/features/volume.md) | Volume of each program, lowering during calls |
| [docs/features/background.md](docs/features/background.md) | Tray, automatic start, quitting, shortcuts, new versions, language, logo |

[README.md](README.md) introduces the app to its users.

## Always

- Commits have an English Conventional Commits title only, with no body or trailers. Never list an AI agent as a co-author or add a "generated with" line. This holds for commits and pull requests, and for every agent.
- Before a commit, `cargo fmt`, clippy (`-D warnings`) and the related tests must pass. `cfg(windows)` code isn't compiled on Linux, so run `scripts/windows-cargo.sh clippy` too.
- Test on Windows only with the separate instance of `scripts/windows-dev-run.sh`. Don't touch the user's installed app, the real settings of Equalizer APO or programs you didn't start unless asked.
- Never wait, or read or write files, on the real-time audio path. No panic may leave `eq-bridge`.
- Write every text on screen in both Korean and English.
- When behavior changes, update the documents in the same commit. Documents are in English.
