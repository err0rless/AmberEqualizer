# Volume

The app changes the same values as the volume mixer of Windows. The rules are in [eq-gui/mixer.rs](../../crates/eq-gui/src/mixer.rs), the connection to the screen in [app/volume.rs](../../crates/eq-gui/src/app/volume.rs) and the calls to Windows in [eq-audio/mixer.rs](../../crates/eq-audio/src/mixer.rs).

## Rules

- 'Windows volume' at the top is the volume of the default output device, the one that the volume keys and the taskbar change. Windows remembers it for each device, so the app neither saves nor restores it.
- 'Output device' and 'Input device' change the default output and microphone of Windows ([eq-audio/default_device.rs](../../crates/eq-audio/src/default_device.rs)). There is no public API for this, so the app calls `IPolicyConfig`, the private interface behind the sound settings of Windows. An update of Windows may break it; the app then reports an error. A separate device for calls stays as it is. While relaying, the default output isn't what the user listens to, so 'Output device' is hidden. Changing 'Input device' also sets the noise removal back to 'Follow the Windows default', so that both use the same microphone.
- The output in the bottom bar opens the same list of outputs. While relaying it chooses the device that the user listens on instead. 'Output setup' below the list opens the output dialog.
- Click a percentage to type a number. Typing one while muted unmutes.
- Windows remembers the usual volumes. The app only deals with **what differs** from them.
- A volume changed while a game runs is only stored for that game (`Game::volumes`) and is restored when the game closes.
- The programs chosen for 'Lower during calls' go down to 40% while a program for calls, such as Discord or KakaoTalk, uses the microphone. `CALLERS` lists these programs. Games aren't in it, because many keep the microphone open all the time.
- The same program has a separate channel with its own volume on each device. The id of the channel tells them apart.

## Restoring

If the app vanished after lowering another program, the user couldn't know why that program is quiet. Keep to this when you change anything here:

- `Mixer::held` stores the original volumes. Save the session file **before** changing a volume.
- `restore_volumes` runs on a normal exit, when quitting from the tray and when the PC shuts down. `eq_audio::Mixer` closes only after all pending changes are done.
- If the app was killed, the next start restores from `held`.
- `follow` never writes the same value twice. What the user changed in Windows stays.

While `MixerStatus::is_settled` is false, the state can't be trusted yet, so nothing is decided. `Pace` sets how often the volumes are read; turn it off when they aren't needed.
