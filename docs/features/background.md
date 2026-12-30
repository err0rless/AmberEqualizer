# Tray, starting and quitting, language, logo

## Tray

[tray.rs](../../crates/eq-gui/src/tray.rs) looks after the icon and its menu in its own thread and sends the chosen item to the UI as a `TrayCommand`. By default, the app stays in the tray when the window is closed (`close_to_tray`).

**A hidden window isn't drawn.** eframe only runs the app when its window is drawn, so the tray thread wakes it every 0.5 seconds with `MainWindow::pulse`. `ctx.request_repaint` alone doesn't run the app while the window is hidden.

## Quitting

- **From the tray:** Asks first if the app is relaying or processing the microphone.
- **Shutdown of the PC (`WM_ENDSESSION`):** Sends `EndNow` without asking. Windows ends the process as soon as this message has been handled, so the handler keeps waking the app and waits up to 4 seconds until everything is saved and the volumes are restored. Quitting takes more than one frame; waking the app only once isn't enough while the window is hidden.
- After a change here, test with the window visible and hidden. The automatic tests don't go through the tray thread or the drawing of Windows.

## Starting

- 'Start with Windows' runs the app with `--minimized`. eframe shows the window after the first frame, so it is hidden after two frames (`hide_in`).
- Only one instance runs (`SingleInstance` in [platform.rs](../../crates/eq-gui/src/platform.rs)), unless `RUST_EQ_DATA` is set.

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
