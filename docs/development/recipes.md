# Recipes

Where to start with common changes. [build-and-test.md](build-and-test.md) says when a change is done.

## Adding a text

Write both languages at the place of use, with `tr` or `tr!` ([conventions.md](conventions.md#code)). Then look at the page in both languages at the smallest size.

## Adding a saved setting

1. Add the field and its default to `Session` ([model.rs](../../crates/eq-gui/src/model.rs)) or a struct inside it. `Session` as a whole has `#[serde(default)]`; the structs inside may not.
2. In `ui/`, only change the value. `settle` saves it about a second later.
3. If it affects the audio, add it to `Applied` and `wanted()` ([app/audio.rs](../../crates/eq-gui/src/app/audio.rs)). Otherwise a change has no effect.

## Adding a function of the system

1. Add a function to the `Backend` trait ([backend.rs](../../crates/eq-gui/src/backend.rs)).
2. Write the real one in `backend/system.rs`. In `backend/demo.rs`, write one that only records the call, with a field in `Log`.
3. Add a test to the file of its topic in [app/tests/](../../crates/eq-gui/src/app/tests).

## Adding a page

1. Add it to `Page` in [app.rs](../../crates/eq-gui/src/app.rs). The compiler points out every `match` that lacks it. The icon and name of its tab go into `pages()` in [app/views.rs](../../crates/eq-gui/src/app/views.rs).
2. Write a `show` in `ui/` that takes a `View` and returns an `Action`, and carry the action out in `app/`. Put the contents into `group`s inside `page::column` ([design.md](design.md)).
3. Whatever has to end when the user leaves the page goes into `leave_page`.

## Adding a built-in preset

Add it to `factory_presets()` in [factory.rs](../../crates/eq-core/src/preset/factory.rs).

- Only use [values with a source and an open license](../features/equalizer.md#sources-of-the-built-in-presets), and end the description with ` · source`.
- Sessions and the list of games store the `factory.*` ids, so never rename one or reuse it with another meaning.
- When you remove a preset, name its replacement in `RETIRED` in [games.rs](../../crates/eq-gui/src/games.rs), so that games keep switching. Without one they get the preset of a new game.
- Add the license to `LICENSE-PRESETS.txt` and to 'Open source notices'.

## Adding a filter parameter

If you add a field to `Band`, check all of these:

- `sanitized()` and compatibility with saved files ([profile.rs](../../crates/eq-core/src/profile.rs))
- Real-time processing ([processor.rs](../../crates/eq-core/src/processor.rs))
- Export and import as text ([eq-core/apo.rs](../../crates/eq-core/src/apo.rs))
- The settings for Equalizer APO ([eq-audio/apo.rs](../../crates/eq-audio/src/apo.rs))
- For dynamic points, the parameters of the plugin ([dynamics.rs](../../crates/eq-bridge/src/dynamics.rs))
- The editor and the graph (`ui/bands.rs`, `ui/graph.rs`)

Relaying and APO have to give the same result.

## Changing the shared memory

If you change the layout or the meaning in [protocol.rs](../../crates/eq-bridge/src/protocol.rs), raise `VERSION`. It is part of the name of the memory, so an app and a DLL of different versions never meet. Then run `scripts/windows-hardware-test.sh plugin_exchanges`.

## Replacing a network

Convert the ONNX file with [convert.py](../../crates/eq-voice/models/convert.py). If saved enrollments (`VoicePrint`) can't be used any more, the app has to ask for a new one (`readable_print` in [config.rs](../../crates/eq-voice/src/config.rs)).
