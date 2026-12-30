# Conventions

## Commits

- Only an English **title** in the Conventional Commits format. No body, no trailers.
- Never list an AI agent as a co-author, whichever agent did the work. No `Co-Authored-By` in commits and no "Generated with …" line in pull requests. Leave them out even if a tool adds them by default or tells you to.
- The scope is the name of a crate: `core`, `audio`, `bridge`, `voice`, `gui`. Leave it out if several are involved.
- Example: `fix(audio): repair the setup of Equalizer APO when something else changes it`
- The remote is `git@github.com:err0rless/AmberEqualizer.git` (`origin`), a public repository. Push only when the user asks. Split large work into commits and test each step.

## Code

- Code, comments, test names and documents are in English.
- Texts on screen are written in Korean and English side by side: `tr("저장", "Save")`, or with values `tr!("{n}개", "{n} items")` ([lang.rs](../../crates/eq-core/src/lang.rs)). They can't be in a `const`, so write a function. If you change one language, change the other.
- Comments give the reasons that the code can't. The purpose of a file is in the `//!` at its top.
- Test names are sentences about the behavior to keep: `a_game_without_its_preset_still_counts`.
- Every `unsafe` has a `// SAFETY:` comment. `unsafe_op_in_unsafe_fn` is an error.
- The ranges of parameters are only defined in `ranges` in [profile.rs](../../crates/eq-core/src/profile.rs). Values from outside go through `sanitized()`.
- Rust 1.89, edition 2024. Don't upgrade tools unless asked.
- Add a dependency only when it is really needed. Enable only the features of the `windows` crate that are used.

## Screen

[design.md](design.md) has the rules for layout, glass and motion.

- Orange accents on dark gray. Colors and fonts are only defined in [theme.rs](../../crates/eq-gui/src/theme.rs).
- Use the buttons, switches and sliders of [widgets.rs](../../crates/eq-gui/src/ui/widgets.rs), and the groups and rows of [page.rs](../../crates/eq-gui/src/ui/page.rs).
- Keep texts short, in plain words. Say what is wrong and what the user can do, and add a `Remedy` button if the app can fix it.
  - Korean: polite style (존댓말). Don't put a particle that depends on the final consonant (을/를, 으로/로) after a name.
  - English: sentence case for buttons and titles.
- If something can be undone, offer 'Undo' in a toast instead of asking first.
- Check in both languages that long names of devices and presets fit the smallest window or end with an ellipsis.
- Redraw less when the window is hidden or nothing plays. Games need the GPU. Motion has to stop when it is done.

## Lines not to cross

- **The user's app and settings:** Test only with a separate instance that has `RUST_EQ_DATA` and `RUST_EQ_APO_CONFIG` set. Don't touch the real settings of Equalizer APO, the installed app or programs you didn't start unless asked.
- **Microphone and speakers:** Don't record the user's microphone or play audible sound without need.
- **Games:** Never add anything that opens a game's process, injects into it or reads its memory. Never write that the app is "safe" or "allowed" with regard to anti-cheat. We can't know that.
- **Audio engine:** `eq-bridge` runs inside `audiodg.exe`. An error there cuts off the sound of the whole PC, so no panic may leave it, and heavy work belongs in the app.
- **Licenses:** The repository is under the MIT license ([LICENSE](../../LICENSE)). If you change the networks, update [models/README.md](../../crates/eq-voice/models/README.md); if you change the sources of the built-in presets, update [LICENSE-PRESETS.txt](../../crates/eq-gui/assets/LICENSE-PRESETS.txt). Update 'Open source notices' in the app as well.
- **Claims about quality:** Compare with other products only with scores measured under the same conditions, and name the conditions and where the app does worse.
