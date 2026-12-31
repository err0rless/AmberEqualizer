# Microphone

The settings are `VoiceConfig` in [config.rs](../../crates/eq-voice/src/config.rs), the whole process is `VoiceProcessor` in [processor.rs](../../crates/eq-voice/src/processor.rs). The input is 48 kHz mono, handled in blocks of 10 ms (480 samples). The processor adds 30 ms (`LATENCY`), and the exchange with the plugin adds more ([below](#exchange-with-the-plugin)).

## Steps

1. **Noise removal** ([suppressor.rs](../../crates/eq-voice/src/suppressor.rs)): by default the small DPDFNet works alone (`light`). For the best quality the large one joins in, and where it removes a distant voice, the result follows the small one. Both ways have the same delay. The large network rests while it isn't needed, and gets a second to listen before it counts in full again. Judging a test recording and enrolling a voice always use both. A lower strength mixes in as much of the original sound.
2. **Block other voices** ([lock.rs](../../crates/eq-voice/src/lock.rs)): keeps only the enrolled voice. `extractor` decides at once, and `judge` checks about a second of speech with the speaker network and corrects the decision.
3. **Tone and volume** ([finisher.rs](../../crates/eq-voice/src/finisher.rs)): evens out both without a delay. What it learned (`Learned`) goes on to the next stream of the same microphone. If the strength of the noise removal changes, it learns the level of the background again.

Work that takes long is done by the `helper` thread. The audio thread passes large memory to it with `Job::Discard` instead of freeing it, and gets the extractor only after it has run once and has all its memory. The buffers for questions and lessons go back and forth. Tests with `largest_piece` watch over this.

`process_recording` handles a whole recording, for the microphone test and for measuring quality. It waits for the answers of the helper thread, so that the result is the same as live.

## Neural network inference (nn/)

Only the layers that are needed are implemented. Each kernel is written once, compiled for AVX-512, AVX2 and a baseline, and picked at run time ([isa.rs](../../crates/eq-voice/src/nn/isa.rs)). If you change a kernel, keep the tests for all instruction sets. If you only tidy up, [compare the fingerprints](../development/build-and-test.md#checking-eq-voice) to confirm that the output is the same.

[models/README.md](../../crates/eq-voice/models/README.md) lists the sources and licenses of the models.

## Exchange with the plugin

[stream.rs](../../crates/eq-bridge/src/stream.rs) sends a block and plays the earlier one that the app has processed. [lateness.rs](../../crates/eq-bridge/src/lateness.rs) decides how long it waits.

- **It waits for one block (10 ms).** The whole delay of a 48 kHz microphone is 40 ms. If the blocks of a device are shorter, it waits for as many as make up 10 ms.
- **If waiting twice as long would have closed two gaps within a minute,** it does so until the stream ends. This includes being a little late all the time. It doesn't count cases where waiting wouldn't help, such as an app that has stopped or a filter that is being rebuilt.
- **While a block is late,** the previous one is continued backwards and faded out over 8 ms. The original sound isn't used, because it would let the noise through.
- **The number of gaps** (`MicStatus::gaps`) and the current delay are shown by 'Check' on the Settings page. `scripts/windows-hardware-test.sh measures_gaps` counts gaps with the real networks. Run it with a game open to see the effect of load.

Don't shorten the look-ahead (20 ms); it costs a lot of quality. With 10 ms less, the PESQ for keyboard noise fell from 2.25 to 1.74.

## Measured quality

Measured on 2026-12-30 and 2026-12-31 with noise removal only, at full strength. The numbers in the README come from here.

| | PESQ | DNSMOS (OVRL) | PESQ, typing | PESQ, neighbor talking |
| --- | :---: | :---: | :---: | :---: |
| No processing | 1.33 | 1.87 | 1.17 | 1.33 |
| RNNoise | 1.44 | 2.89 | 1.63 | 1.30 |
| Krisp VIVA Tel v2 | 1.54 | 2.68 | 1.76 | 1.34 |
| Krisp VIVA Pro v1 | 1.56 | 2.75 | 1.73 | 1.50 |
| AmberEQ, light (default) | 1.61 | 3.03 | 1.85 | 1.43 |
| AmberEQ, best quality | 1.67 | 3.06 | 1.95 | 1.47 |
| Hamsa Safi v1 | 1.74 | 3.11 | 2.04 | 1.47 |

- The 188 English recordings were rebuilt from the file list of the [Hamsa Safi benchmark](https://github.com/hamsa-ai/hamsa-safi-v1-fast): speech from FLEURS, noise from MS-SNSD, the same levels. The scores of the others are the ones it publishes for each recording (CC BY 4.0). The noise was cut at other positions, but the scores without processing nearly match (1.33 and 1.87 here, 1.35 and 1.90 there).
- The recordings were rebuilt on 2026-12-31. Before that, the best quality got 1.66, 3.06, 1.94 and 1.44.
- Compared with light, the best quality is closer to the clean voice in 89 % of the recordings, but by little, and leaves as much noise.
- Time for a block of 10 ms on a Ryzen 7 9700X (Linux, `speed` with `paced`): light 0.5 ms, best quality 1.6 ms.
- Krisp was tested by Hamsa with its developer kit. Whether Discord uses the same models is unknown.
- In [another test](https://github.com/naga-pavan12/sotto/tree/HEAD/bench) with the Krisp app for Mac, Krisp did about as well as DeepFilterNet3, so the real difference may be smaller.
- Nobody rated the recordings by ear, and there is no test with Korean speech or during a real call.

### Other networks

Tested on the same recordings on 2026-12-31, to see whether a change is worth it.

| | PESQ | DNSMOS (OVRL) | Why not |
| --- | :---: | :---: | --- |
| [Inworld Voice Isolator](https://huggingface.co/inworld/voice-isolator), realtime, 63 ms | 1.82 | 3.11 | 58 million parameters. 10 ms of sound took 50 ms on the CPU and 22 ms on an RTX 4060 Ti, with its own PyTorch code |
| The same with 43 ms | 1.78 | 3.08 | As above |
| [FastEnhancer](https://github.com/aask1357/fastenhancer) L, 16 kHz, DNS | 1.56 | 3.01 | Lower scores. Its weights come without a clear license for commercial use |
| FastEnhancer M, 48 kHz | 1.51 | 2.92 | As above |

## In the app (eq-gui)

- [voice/live.rs](../../crates/eq-gui/src/voice/live.rs): connects the running filter to the UI. If the networks can't start, the microphone passes through.
- [voice/test.rs](../../crates/eq-gui/src/voice/test.rs): judges volume and noise from a recording of 5 seconds and plays it before and after processing. It only suggests what would really help (`VoiceConfig::can_raise`).
- [voice/enrollment.rs](../../crates/eq-gui/src/voice/enrollment.rs): enrolls a voice. Pauses don't count, and a mix of several people is refused.
- [app/microphone.rs](../../crates/eq-gui/src/app/microphone.rs): states (`MicState`) and actions.

Recordings stay in memory and are never written to a file. The session stores the `VoicePrint` of the enrolled voice.

No virtual audio cable is needed. Equalizer APO processes the sound inside the microphone device, so Discord and games keep using the usual microphone.

## Muting

[keys.rs](../../crates/eq-audio/src/keys.rs) mutes the microphone in Windows, so it affects all apps, with or without noise removal. It is the microphone chosen on the page, or the Windows default.

- **The key** (Pause by default) is one of the [shortcuts](background.md#shortcuts). Unlike the others it works in the thread of the keys and doesn't wait for the UI, which only runs twice a second while the window is hidden.
- **The sound** (`MuteSound` in [sounds.rs](../../crates/eq-gui/src/sounds.rs)) tells what the key did, because nobody sees the window in a game. There are three to choose from. Muting starts lower than its end, so one can tell them apart by the first note even if a shot covers the rest.
- With 'My own', the user records each of the two sounds or takes it from a file ([app/keys.rs](../../crates/eq-gui/src/app/keys.rs)). `prepared` cuts off the silence, limits it to 2.5 seconds and gives it the loudness of the others. The result is kept as a WAV file in the settings folder. Until there is one, 'Bell' plays.
- Files are read with Media Foundation ([file.rs](../../crates/eq-audio/src/file.rs)). It is loaded only then, because the N editions of Windows lack it and the app would not start there otherwise.
- **In the app,** the left end of the bottom bar ends it on every page, and the menu of the tray has a switch for it. The thread of the keys needs a moment to do it, so `Keys::expect_mute` shows the wanted state until then. Otherwise the switch would jump back and forth.
- **It stays muted after the app has ended.** Nobody should be heard because an app was closed or crashed. The app shows a mute that something else has set, too.
- A muted microphone delivers digital silence. If another program opens it meanwhile, its plugin instance can't be told from a new generation and joins the existing stream (`Tap::is_guess` in [stream.rs](../../crates/eq-bridge/src/stream.rs)). With the first sound it gets a stream of its own if the contents differ.
