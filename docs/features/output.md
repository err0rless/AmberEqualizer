# Connecting the output, and the check

## Two methods (`OutputMethod`)

- **Apo (default):** Needs Equalizer APO and adds no delay. Each device has to be set up once with `DeviceSelector.exe`, which may require a restart. It looks for Qt in the current folder, so `shell_open` starts it in its own.
- **Relay:** Captures the default output and plays it on another device, without Equalizer APO. It adds a delay and needs two output devices. If the app is closed, nothing is heard on the device the user listens to, so it asks before quitting.

## Installing Equalizer APO

If it is missing, the output and microphone dialogs offer 'Install' ([installer.rs](../../crates/eq-audio/src/installer.rs), [app/installation.rs](../../crates/eq-gui/src/app/installation.rs)). The app downloads it only after this click. The only other connections to the internet are those for [new versions](background.md#new-versions) of the app.

1. Downloads the official installer from SourceForge. The version, size and SHA-256 are fixed in `installer.rs`, so a changed file is refused. For a new version, update all of them and run the hardware test `the_official_installer`.
2. Checks the file while nobody else can write to it, and runs it as administrator with `/S`, which skips its pages.
3. The installer opens `DeviceSelector.exe`, where the user has to check the devices. It has no option to choose them, and as it runs as administrator, the app can't operate it. The dialog therefore names the devices to check. Writing its registry keys ourselves would mean to copy its logic for drivers, backups and access rights.
4. The tool restarts the audio service and tests the devices. It only asks for a restart of the PC if that wasn't enough.

- The app doesn't look for Equalizer APO until the installer has ended, as the registry names it earlier. Otherwise it looks every 2 seconds while it is missing, so an installation by hand is noticed as well.
- Closing the dialog stops the download, but not an installer that already runs.
- On processors other than x64 the app only links to the download page. The plugin doesn't work there either.
- The file isn't part of the app, because Equalizer APO is under the GPL.

## A sound for each device

The rules are in `Outputs` in [outputs.rs](../../crates/eq-gui/src/outputs.rs). At first all devices share one sound. Only devices with 'Own sound for this device' turned on in the output dialog have their own.

- `session.profile` and `preset_id` are always the sound of **the device in use**. The sounds of the others and the shared one are kept in `session.outputs`.
- When the device changes, `Model::follow_output` swaps them. Edits are then removed from the undo history, because undoing them would bring back the sound of the other device.
- Turning the own sound off returns to the shared one. Turning it on again brings back the last own sound.
- Devices are found by GUID. A USB device gets another GUID in another port, so a device with the same name counts as the same one if the stored one is absent. If both were ever connected at once, they are remembered as different (`twins`).
- Turning the equalizer on or off applies to all devices.

## The settings file for Equalizer APO

`Setup` in [eq-audio/apo.rs](../../crates/eq-audio/src/apo.rs) makes the contents of `rust-eq.txt`.

- `If: stage != "capture"` around everything keeps the equalizer away from the microphone.
- If a device has its own sound or a [headphone correction](equalizer.md#headphone-correction), the file is split with `If: tolower(deviceGuid) == …`, `ElseIf` and `Else`. This way the right sound applies to devices other than the default output and after the app is closed. `Device:` isn't used because it can't express 'all others'.
- Headsets run at 8 to 16 kHz during calls. Filters become unstable if the sample rate is too low for them, so `If: sampleRate` leaves these out.
- The `Include` line goes to the very top of `config.txt`. Below a `Channel:` or `Device:` it would only apply to a part. Everything else in the file is kept byte for byte.
- `config.txt` saved as UTF-16 isn't supported and is reported as an error.
- If both the equalizer and the microphone are off, only the contents of `rust-eq.txt` are emptied. The `Include` line stays.
- **After the app is closed, the equalizer goes on with the last settings,** because Equalizer APO reads the file. So `on_exit` writes the settings one last time without temporary states such as hearing the original, a measurement or a check. The microphone passes through unchanged without the app.

`verify` checks the setup about every 5 seconds and repairs it if another program removed the file or the `Include` line. While the app runs, they therefore come back even if deleted by hand. A `rust-eq.txt` with the header of the app isn't overwritten if it may belong to another Windows user.

## The plugin (eq-bridge)

[vst.rs](../../crates/eq-bridge/src/vst.rs) only implements the part of VST 2.4 that Equalizer APO uses. The names of the parameters decide the job (`Role`) of an instance.

| Parameter | Job |
| --- | --- |
| `Mic` | Exchanges the microphone with the app |
| `Level` | Boosts quiet sounds |
| `Check` | Tells the app that sound gets here |
| `S0`, `F0`, `G0`, `Q0`, `T0`, `S1`… | Shape, frequency, gain, Q and threshold of the dynamic points |

- A name has to fit into 8 bytes.
- When the settings change, Equalizer APO runs the new and the old instance together for a moment. `Stream` and `Member` deal with this and with several pairs of channels.
- The plugin only connects to the shared memory inside `audiodg.exe`, because the editor of Equalizer APO loads it too.
- `contain` stops a panic. From then on, that instance passes the sound through.

## The check

'Check' on the Settings page is in [check.rs](../../crates/eq-gui/src/app/check.rs). It plays silence for 3 seconds, looks for a sign from the `Check` instance and uses `Facts` to find:

- Devices with audio enhancements turned off, and loudness equalization
- Programs that play on a device without the equalizer
- Other settings in Equalizer APO

The results are a `Finding` with a `Remedy` ([finding.rs](../../crates/eq-gui/src/finding.rs)). [notices.rs](../../crates/eq-gui/src/app/notices.rs) makes the permanent notices at the top of a page.
