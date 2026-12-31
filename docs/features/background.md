# Tray, starting and quitting, shortcuts, new versions, language, logo

## Tray

[tray.rs](../../crates/eq-gui/src/tray.rs) looks after the icon in its own thread and tells the UI about clicks with a `TrayCommand`. By default, the app stays in the tray when the window is closed (`close_to_tray`).

**A hidden window isn't drawn.** eframe only runs the app when its window is drawn, so the tray thread wakes it every 0.5 seconds with `MainWindow::pulse`. `ctx.request_repaint` alone doesn't run the app while the window is hidden.

While the microphone is muted, the icon has a red dot ([mute.rs](../../crates/eq-gui/src/mute.rs)) and its tooltip says so. The button in the taskbar has none on purpose: there it looks like an unread message.

### Menu

The menu isn't one of Windows but a small window of egui ([app/tray.rs](../../crates/eq-gui/src/app/tray.rs) opens it, [ui/tray.rs](../../crates/eq-gui/src/ui/tray.rs) draws it). It stays open while the user switches things and tries presets, and closes when the keyboard focus goes elsewhere, with Escape, or with 'Open' and 'Quit'.

- It has switches for the equalizer, the noise removal and muting. The one for muting is red while it is on.
- It is a deferred viewport, so it paints on its own while the main window is hidden. What the user picks waits in `Shared` until the main window runs, which `Backend::waker` causes at once.
- eframe can't place a window on a screen with another scale. It makes the window hidden, then `MenuWindow` in [platform/menu.rs](../../crates/eq-gui/src/platform/menu.rs) finds it by its title, places it and lets it paint while DWM hides it. It appears after three frames.
- Windows only lets a program take the focus right after the click. The tray thread therefore takes it before the window exists. Without the focus the menu wouldn't notice a click elsewhere.
- What its glass shows is a picture of the screen that `MenuWindow::place` takes right before the menu appears. It only stays in memory, and doesn't change while the menu is open. The window is cut to a round shape a little larger than the menu, and the same picture fills its edge, so it looks as if the shadow lay on the desktop. A really transparent window needs a pixel format that some graphics drivers don't have, and eframe wouldn't start without it.
- A click on the edge or outside closes the menu.
- A window with a shape gets an old white title bar from Windows for a moment when it loses the keyboard. `without_title` in `platform/menu.rs` keeps Windows from painting it.
- In tests the menu lies in the main window. A message posted to the window `rust-eq-tray` (`WM_APP` with `WM_RBUTTONUP`) opens it on Windows without the mouse, but then without the focus.

## Quitting

- **The window:** Its close button and Ctrl+W do the same (`handle_close` in [app/background.rs](../../crates/eq-gui/src/app/background.rs)): the app stays in the tray, or ends if `close_to_tray` is off. Ctrl+W works on every page, also with a dialog open.
- **From the tray:** Asks first if the app is relaying or processing the microphone.
- **Shutdown of the PC (`WM_ENDSESSION`):** Sends `EndNow` without asking. Windows ends the process as soon as this message has been handled, so the handler keeps waking the app and waits up to 4 seconds until everything is saved and the volumes are restored. Quitting takes more than one frame; waking the app only once isn't enough while the window is hidden.
- After a change here, test with the window visible and hidden. The automatic tests don't go through the tray thread or the drawing of Windows.

## Starting

- 'Start with Windows' runs the app with `--minimized`. eframe shows the window after the first frame, so it is hidden after two frames (`hide_in`).
- Only one instance runs (`SingleInstance` in [platform.rs](../../crates/eq-gui/src/platform.rs)), unless `RUST_EQ_DATA` is set.
- Up to v2 the file was called `rust-eq.exe`. `adopt_autostart` in [platform.rs](../../crates/eq-gui/src/platform.rs) moves the entry for automatic start to the present file if the old one lies next to it or is gone, and [shortcut.rs](../../crates/eq-gui/src/shortcut.rs) does the same for an icon pinned to the taskbar next to it. Other shortcuts stay with the old file. The app never deletes it.

## Shortcuts

Inside the window, Ctrl+1 to Ctrl+5 open the pages in the order of the bar, and Ctrl+Tab and Ctrl+Shift+Tab go to the next and the previous one, around the end too (`page_from_keys` in [app/views.rs](../../crates/eq-gui/src/app/views.rs)). They do nothing while a dialog is open. egui takes every Tab for a move of the focus, so that is undone. Ctrl+W [closes the window](#quitting).

Four things have a key that works in all programs: muting, noise removal, the equalizer and the output device (`Shortcut`). They are set on the Settings page, the one for muting also on the Mic page.

- The keys are registered with `RegisterHotKey`, the ordinary way of Windows ([keys.rs](../../crates/eq-audio/src/keys.rs)). There is no keyboard hook, and the app doesn't read other keys. Other programs don't get the key meanwhile. If another program has registered it first, the page says so.
- Only muting has a key from the start. Any other key may already do something in a game, so the user chooses.
- Each key does one thing. Choosing one that is in use moves it (`Session::set_key`) and tells the user.
- `RegisterHotKey` only reacts to the exact combination, but players hold Shift to run. Keys that nobody combines are therefore also registered with Shift and Alt, and with Ctrl except for Pause: Ctrl+Pause is Break, which stops programs.
- The thread hands all keys but the one for muting to the app and wakes it, so they work while the window is hidden (`App::use_shortcut`). A short sound confirms them.
- The key for the output goes through the active devices in the order of Windows and skips those that are turned off below it (`Shortcuts::skipped`). When relaying, it changes the device that the user listens on instead of the Windows default.

## New versions

The app asks GitHub about the latest release 10 seconds after the start and then once a day ([app/updates.rs](../../crates/eq-gui/src/app/updates.rs), [updates.rs](../../crates/eq-gui/src/updates.rs)). If its number is higher than the own one, the Settings tab gets a dot and the page a card with 'Update'. The first group of the page, above that card, shows the logo with the own version, whether that is the latest as far as the app has asked, and 'Check now', which also works while the app doesn't look by itself.

- It never downloads or installs a version by itself, only after a click on 'Update'.
- The requests have only the name of the app in them. Anything else about the user or the PC must stay out. The switch 'Look for new versions' turns it all off, except for 'Check now'.
- If the question fails, nothing is shown unless the user asked by hand. It asks again after an hour.
- The own number is `version` in `Cargo.toml`, and that of a release is its tag (`Version`). See [releases.md](../development/releases.md). The old tags `v1` to `v5` count as 1.0.1 to 1.0.5. The apps v4 and v5 can't read a tag like `v1.0.6`, so they never offer it.
- A release without `amber-eq.exe.sig`, like all up to v3, only gets a link to its page.

### Installing one

1. **Download:** `fetch` first makes `amber-eq.exe.new` next to the program, to find out whether it can write there. Then it gets the signature and the program into memory. Only what is signed gets into the file.
2. **Signature:** It covers the version and the SHA-256 (`statement`), so neither a changed file nor an old version with a new number is accepted, whoever controls the release page. The public key is in the app ([signature.rs](../../crates/eq-audio/src/signature.rs)).
3. **Waiting:** The app doesn't restart during a game, a measurement or a recording, or while a dialog is open (`is_busy`). The card says so. During a game the update can't be started either. That holds for every game of the list, also without automatic switching (`App::is_playing`).
4. **Exchange:** The program is renamed to `amber-eq.exe.old`, which Windows allows while it runs, and the new file gets its name. The old file stays until the next update.
5. **Restart:** The app closes as usual. When everything is saved and `SingleInstance` is free, `restart` starts the new version with `--updated`. If the window couldn't be seen, the new one starts hidden too.
6. **Proof:** After three frames the new version sets the event `Local\rust-eq-started`, and the old process ends. If the new one ends with an error before, the old file comes back and starts with `--restored`. Either way a message tells the user.

Noise removal and relaying stop for the few seconds of the restart. The card warns if they are in use.

**Trying it out:** Build with `RUST_EQ_RELEASES` set to a Windows folder, and the app takes `latest.json` (`{"tag_name": "v900000.0.1", "assets": [{"name": …, "size": …}, …]}`) and the files from there instead of GitHub. Sign them with a number that no release will ever have, and delete them afterwards. The folder is fixed at build time, so that nothing can lead a published app elsewhere. Never publish such a build. Cases to try: a newer version, a program that ends with an error, and a file changed after signing.

## Language

The app speaks Korean and English. Both texts stand side by side where they are used (`tr` in [lang.rs](../../crates/eq-core/src/lang.rs)). The whole process shares the current language, because the tray and the audio threads make texts too.

- Until the user chooses one, `Session::language` is empty and the display language of Windows decides: Korean, or English for everything else.
- A change applies at once. The built-in presets get their names anew (`PresetLibrary::translate`), and toasts and results of a check that are already there are removed.
- `Game::title` shows the games listed from the start in the current language. Names given by the user stay as they are, for games and for presets.
- Tests share one process, so they only change the language of their own thread, with `set_own_language`.
- The header of `rust-eq.txt` isn't translated. The app recognizes its own file by it.

## Logo

The logo chosen in the settings (`Session::logo`) applies at once to the title bar, the taskbar and the tray (`Backend::set_logo`). The icon of the executable is fixed when it is built, so Explorer always shows the default logo.

An icon pinned to the taskbar shows the picture of its shortcut, not of the window, even while the app runs. So [shortcut.rs](../../crates/eq-gui/src/shortcut.rs) looks for pinned shortcuts to this executable, sets them to another icon inside it (in the order of `Logo::ALL`) and tells Explorer. An icon that the user picked stays. The shortcut changes at once, but the taskbar of Windows 11 usually doesn't read it again and keeps the old picture. None of these changed it reliably: `SHCNE_UPDATEITEM` (for the shortcut and the executable), `SHCNE_ASSOCCHANGED`, `ie4uinit -show`, a separate `.ico` for each logo, restarting the app. Restarting Explorer does. That is why the settings say that the icon changes after restarting the PC.

`ViewportBuilder` gets an empty icon, so that eframe doesn't replace the icon of the window later.
