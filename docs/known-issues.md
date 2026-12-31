# Known limits

Remove an entry once it is fixed. Add new limits together with the reason.

## Not verified in real use

These were only covered by automatic tests and the separate instance.

- Switching and volumes inside real games (Overwatch, PUBG), and the results of measuring in a real match (only tried in the training range of PUBG)
- The microphone during real Discord calls, and 'Lower during calls'
- The shortcuts inside real games, and two programs in different audio modes on a microphone that was muted when the second one started
- Installing Equalizer APO from the app. The download and its checksum were tested on Windows, but not running the installer with `/S` from the app, nor what follows on a PC without Equalizer APO.
- Dynamic points inside the real Equalizer APO
- A sound for each device inside the real Equalizer APO. The conditions were evaluated with the same math library (muparserx).
- The headphone correction inside the real Equalizer APO, and by ear. The values and the resulting filters were compared with the files of AutoEq.
- An update through GitHub from start to end, as v4 is the first version that can do it. The download was tested with v3, and the signature, exchange, restart and return to the old version with files from a folder on Windows.
- Shutting down a real PC. Only the messages of a shutdown were sent.
- Glass and motion in a real Windows window, the CPU and GPU load meanwhile, and reading the animation setting of Windows. They were drawn and tested on Linux without a window.

## Not fixed

| What | Why |
| --- | --- |
| If two Windows users run the app at once, they can fight over the one `rust-eq.txt` | Rare. The repair only avoids overwriting in turns |
| Quitting from the tray while typing the name of a new preset loses the name | Little harm |
| If an imported file only has numbers with a comma like `8,000`, 8000 and 8.000 can't be told apart | The format doesn't say |
| With more than two channels, boosting quiet sounds links the channels one block late | Each pair of channels has its own plugin instance |
| `config.txt` saved as UTF-16 | Reported as an error and left unchanged |
