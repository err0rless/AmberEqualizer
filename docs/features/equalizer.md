# Equalizer and presets

## Processing (eq-core)

- A `Profile` has an output gain (`preamp_db`, `auto_preamp`), boosting of quiet sounds (`leveling`) and up to 20 `Band`s.
- `auto_preamp` lowers the gain by the highest point of the curve to prevent clipping. Points that **cut** dynamically don't count, points that **boost** dynamically do: they are still boosting at the moment a loud sound starts. A shelf with a high Q rises above its own gain beside its frequency; the search looks there as well (`Band::overshoot_freq`).
- `Processor` does everything when relaying. `Dynamics` only does the dynamic points, in the plugin.
- Every change has to be smooth, without clicks. `remove_invalid` stops bad input such as `NaN`.

## Dynamic points

With a `Band::threshold_db`, the gain changes with the level of the sound around that frequency.

- A negative gain only cuts what is **louder** than the threshold. A positive gain only boosts what is **quieter**.
- The gain changes gradually over 12 dB above the threshold, or 1.25 times the gain if that is more. This keeps loud sounds from becoming quieter than quiet ones (`Band::share`).
- [detector.rs](../../crates/eq-core/src/detector.rs) measures the level **before** the filters. That is why the plugin comes first with APO too.
- The live display is computed by `Follower`. It isn't read from the actual processing.
- Without the plugin, the points become normal ones that always apply.

## Boosting quiet sounds

[leveler.rs](../../crates/eq-core/src/leveler.rs) boosts sounds below about -12 dB and leaves loud ones as they are. The boost is largest at -40 dB. Below -60 dB it shrinks again, because such sounds are taken for noise. It delays the sound by 1.5 ms, so that the gain is already down when a loud sound starts. Otherwise gunshots begin with a click. The first peak can still be raised slightly, so a `Limiter` always follows.

## Presets

- [preset/factory.rs](../../crates/eq-core/src/preset/factory.rs) has the built-in presets, [preset.rs](../../crates/eq-core/src/preset.rs) the library with those of the user.
- Built-in presets have ids like `factory.*`, those of the user `user.<number>`. `factory.flat` is 'Original'.
- The ids of user presets are never used twice. Games or the undo history may refer to a deleted one, so `PresetLibrary::reserve` blocks it. If a file has the same id twice, the second preset gets a new one.
- Deleting can be undone and doesn't change the current sound.
- If the user adjusts the preset of a running game and saves it as a new one, the game gets the new preset.

### Sources of the built-in presets

Never make up values. Take them from a source and name it at the end of the description. The description is shown below the name of the preset and as a tooltip in the list. The licenses are in 'Open source notices' in the app.

| Source | Presets | How they were carried over |
| --- | --- | --- |
| Winamp (`builtin.json` of [Webamp](https://github.com/captbaritone/webamp), MIT) | Full bass, Pop, Rock, Electronic (Techno), Dance, Club, Party, Reggae, Classical, Live | The originals are not filters but 10 points of a curve within ±12 dB. Approximated with 8 points. Most of it is within 1 dB, only the highest treble of Dance and Party is off by about 2 dB |
| Perfect EQ and Boosted by Ziyad Nazem ([EasyEffects-Presets](https://github.com/JackHack96/EasyEffects-Presets), MIT) | Perfect EQ, Bass boost (Boosted) | Same values |
| `src/apo.rs` of [Fone FPS](https://github.com/unkdevv/fone-fps) (2026-12-31, MIT) | Footsteps, Competitive, Softer explosions (Anti-explosion), Voice chat (Voice) | The originals are 10 points of a `GraphicEQ` curve. Approximated with 10 points, within 0.5 dB |
| `sounddeck.py` of [Sound Deck](https://github.com/Pnipper/sound-deck) (2026-12-31, MIT) | Battle royale | Same filters |

**Only use values with an open license.** The app once had values from SteelSeries Sonar, which were removed because no license allows sharing them. The same goes for values shared by a community without a license. The two sources for games were chosen for their clear license; nothing shows that they are widely used. No openly licensed values made for Overwatch or PUBG were found.

## Import and export

[apo.rs](../../crates/eq-core/src/apo.rs) reads and writes the format of Equalizer APO and of `ParametricEQ.txt` from AutoEq.

- Lines that can't be expressed are counted as `skipped` and values cut to their range as `limited`, and the user is told. Nothing is dropped silently. That includes commands that limit the filters to a device, a stage or a condition (`Device:` other than `all`, `Stage:`, `If:`): the filters are read, the restriction is counted.
- The format has no boosting of quiet sounds and no dynamic thresholds. They are stored as comments, `# Leveling:` and `# Threshold:`. The automatic preamp is exported as the gain that results from it, for other programs, followed by the comment `# Preamp: auto`, which makes it automatic again when we import it.
- `kHz` isn't a unit of Equalizer APO, so such lines are skipped. Whether a comma is a decimal or a thousands separator is decided from the whole file.

## Headphone correction

The user chooses the model of the headphones at the bottom of the preset list, and ten filters that even out its sound apply together with every preset ([headphones.rs](../../crates/eq-gui/src/headphones.rs), the dialog in [ui/headphones.rs](../../crates/eq-gui/src/ui/headphones.rs)).

- The row in the preset list shows what it does above the model, and its icon has a curve. With the model on top it looked like the choice of the output.
- The graph shows it as a second, light curve: that of the preset with the correction on top, which is what is heard (`Painting::corrected_curve`). The knobs stay on the orange one of the preset. The line below the title explains the light curve, and takes the place of the description of 'Original', which would say that nothing is changed.
- It belongs to **the output device**, whether that has its own sound or not. `Outputs` keeps it, `Outputs::sounds` adds it, and `App::wanted` does the same for the device in use. The preset doesn't change, so it isn't marked as edited, and an export doesn't contain the correction.
- `Profile::corrected` puts these bands behind those of the user, because the display of dynamic points counts bands from the start. An automatic output gain covers both. One set by hand gets lower by what the correction needs, and the panel shows the sum.
- The gain may reach ±20 dB, unlike that of the points (`sanitized_correction`). `Processor` has room for `MAX_CORRECTION` more filters.
- 'Hear original' and measuring a game leave it out.
- The session keeps the values themselves, so an update with other data doesn't change the sound. `is` tells whether the model is still in the data.
- **Search:** Names are compared without spaces, hyphens and accents, and '+' counts as 'plus'. All names are in English, so `KOREAN` translates brands and series, even while a syllable is unfinished. The name of the output device can suggest models, which mostly works for wireless headphones.

The data comes from [AutoEq](https://github.com/jaakkopasanen/AutoEq) (MIT), commit `7ae0f56` of July 2025: the measurement it recommends for each of 6,032 models. `scripts/headphones.py` packs it into `assets/headphones.bin` (0.5 MB) and describes the format. For newer data, run it on a new clone and update the count in the test `the_data_is_complete`.
