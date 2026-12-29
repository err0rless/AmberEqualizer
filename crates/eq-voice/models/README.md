# Networks

These networks were made by others and are a part of the program. Their files were
converted: the numbers were renamed, reordered and rounded to 16 bits, or to 8 bits in
the layers that only look at a voice. Nothing was trained here.

## DPDFNet: noise suppression

- Files: `dpdfnet2.bin`, `dpdfnet8.bin`
- Authors: Ceva. D. Rika, N. Sapir and I. Gus, "DPDFNet: Boosting DeepFilterNet2 via
  Dual-Path RNN", 2025, arXiv:2512.16420
- Source: https://huggingface.co/Ceva-IP/DPDFNet (`dpdfnet2_48khz_hr.onnx`,
  `dpdfnet8_48khz_hr.onnx`), code at https://github.com/ceva-ip/DPDFNet
- Licence: Apache License 2.0, see `LICENSE-APACHE-2.0`
- Further changes: the filter looks less far ahead than in the original, so that the
  voice arrives sooner

## VoxLock Attunz A35: separates the enrolled voice from others

- File: `voxlock-a35.bin`
- Authors: Attunz, derived from VoxLock-Distill and from VoxLock by Arbaz Siddiqui
- Source: https://huggingface.co/KTrox/VoxLock-Attunz (`onnx/voxlock_attunz_a35`)
- Licence: Apache License 2.0, see `LICENSE-APACHE-2.0` and `NOTICE-VOXLOCK-ATTUNZ`

## ECAPA-TDNN 512 LM: tells voices apart

- File: `ecapa.bin`
- Authors: WeSpeaker
- Source: https://huggingface.co/Wespeaker/wespeaker-ecapa-tdnn512-LM
  (`voxceleb_ECAPA512_LM.onnx`)
- Licence: Creative Commons Attribution 4.0,
  https://creativecommons.org/licenses/by/4.0/
