# Networks

The weights below are part of the program. `convert.py` has made them from the
published ONNX files: the numbers were renamed, reordered and rounded to 16 bits,
or to 8 bits in the layers that only look at a voice. Nothing was trained here.

| File | What it does | Source | Licence |
| --- | --- | --- | --- |
| `dpdfnet2.bin`, `dpdfnet8.bin` | noise suppression at 48 kHz | DPDFNet by Ceva, `dpdfnet2_48khz_hr.onnx` and `dpdfnet8_48khz_hr.onnx` from [Ceva-IP/DPDFNet](https://huggingface.co/Ceva-IP/DPDFNet), code at [ceva-ip/DPDFNet](https://github.com/ceva-ip/DPDFNet) | [Apache 2.0](LICENSE-APACHE-2.0) |
| `voxlock-a35.bin` | finds the enrolled voice in a mixture | VoxLock Attunz A35 by Attunz, `onnx/voxlock_attunz_a35` from [KTrox/VoxLock-Attunz](https://huggingface.co/KTrox/VoxLock-Attunz), derived from VoxLock-Distill and VoxLock | [Apache 2.0](LICENSE-APACHE-2.0), [notice](NOTICE-VOXLOCK-ATTUNZ) |
| `ecapa.bin` | tells voices apart | ECAPA-TDNN 512 LM by WeSpeaker, `voxceleb_ECAPA512_LM.onnx` from [Wespeaker/wespeaker-ecapa-tdnn512-LM](https://huggingface.co/Wespeaker/wespeaker-ecapa-tdnn512-LM) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |

DPDFNet is described in D. Rika, N. Sapir and I. Gus, "DPDFNet: Boosting
DeepFilterNet2 via Dual-Path RNN", 2025, arXiv:2512.16420. The program applies its
filter with less look-ahead than the original, see `src/denoiser.rs`.

The program has to show these names and licences to its users, for example in an
about page. The speaker networks were trained on VoxCeleb, a collection of public
interviews; the notice of VoxLock Attunz asks everybody who sells a product to
check whether that is acceptable for them.
