# Switching by game, and measuring

## Switching

The rules are in `Games::follow` in [games.rs](../../crates/eq-gui/src/games.rs). About every 2 seconds it looks at the **file names** of the running programs, and at nothing else. Overwatch (`Overwatch.exe`) and PUBG (`TslGame.exe`) are listed from the start.

- Each game has a switch of its own (`Game::automatic`) besides the one for all (`Games::enabled`). A game that is left out isn't followed at all: no preset, no volumes of its own, and other games go first. Turning either off during a game counts as its end.
- When a game starts, the state before it is stored in `Active::before` and the preset of the game is chosen.
- A game counts as closed once it hasn't been seen for 5 seconds. Some games restart themselves.
- If the user chose another preset during the game, nothing is brought back afterwards.
- A preset that is saved while the sound of a game is in use belongs to the game, even if that ends before the name is typed. One from before the game leaves the game alone, and the sound returns to it afterwards (`App::save_new`).
- `Active` is saved with the session. If the app is closed in between, the next start can still bring the sound back.
- A game whose preset was deleted still counts as running, because it can have its own volumes. If another game with a preset runs too, that one comes first.
- A switch is a single undo step.
- If the output device changes during a game, the preset of the game stays, and only the sound to return to becomes that of the new device. If the user chooses another preset during the game, the sound of the game is over on all devices.

`Game::advice` recommends sound settings inside the game. Only add what you have verified.

## Measuring

The app records the sound of a game and suggests a preset that brings out footsteps.

- Procedure: [measuring.rs](../../crates/eq-gui/src/measuring.rs). After 8 seconds to get ready, beeps ask to stand still for 4 seconds, to run for 8 and to shoot for 8. Nobody has to look at the window.
- Calculation: [measurement.rs](../../crates/eq-core/src/measurement.rs). It compares the levels of footsteps and gunshots in each band, makes a curve and sets dynamic thresholds for the points that cut and boost.
- The user chooses a `Strength` in the result, 'Strong' unless changed. It alone decides about `leveling`: the preset before may be a measured one, and then a gentler choice would change nothing. Boosting footsteps in the curve alone hardly helps, because the automatic preamp takes it back. So 'Normal' and 'Strong' raise what is quiet with `Profile::leveling`.
- They also always boost 2.8 kHz by 6 dB (`SHARPENER`), where footsteps stand out most from wind. In a recording of the PUBG training range, this raised the surroundings by 7 dB less while footsteps, even 18 dB fainter ones, lost only 1 to 2.5 dB. Boosting it only while it is quiet raised the surroundings more than the footsteps.
- In that recording, footsteps and gunshots changed by -0.6 and -3.2 dB (gentle), +7.0 and -4.9 dB (normal), +13.4 and -4.6 dB (strong). The price: quiet surroundings such as wind rise too, by 8 dB with 'Strong'.
- Don't cut deeper than 6 dB to make shots quieter. Dynamic cuts of 13 dB moved by up to 10 dB within a single shot, and a user heard that at once.
- `Measurement::change` estimates these numbers for the result. In that recording it was within 1 dB.
- Bands below 100 Hz are never boosted. The ear hardly hears them, and the automatic preamp would lower the footsteps by as much.
- Bands above 5 kHz stay untouched. They hold the cues that tell front from back and up from down.
- The equalizer is empty meanwhile (`App::wanted`), because dynamic thresholds refer to the sound before processing.
- If there is no sound, or footsteps and gunshots can't be told apart, it doesn't make up values but gives the reason as a `Flaw`.

The recording uses the loopback capture of Windows for a single process ([programs.rs](../../crates/eq-audio/src/programs.rs)). The process of the game isn't touched.
