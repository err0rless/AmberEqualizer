# 마이크

설정은 [config.rs](../../crates/eq-voice/src/config.rs)의 `VoiceConfig`, 전체 흐름은 [processor.rs](../../crates/eq-voice/src/processor.rs)의 `VoiceProcessor`에 있습니다. 입력은 48kHz 모노, 처리 단위는 10ms(480샘플), 처리기의 지연은 30ms(`LATENCY`)입니다. 여기에 플러그인과 주고받는 지연이 더해집니다([아래](#플러그인과-주고받기)).

## 처리 순서

1. **소음 제거** ([suppressor.rs](../../crates/eq-voice/src/suppressor.rs)): DPDFNet 큰 모델과 작은 모델을 함께 씁니다. 큰 모델이 멀리 있는 목소리를 지우면 작은 모델을 따릅니다. 강도를 낮추면 원래 소리를 그만큼 섞습니다.
2. **내 목소리만** ([lock.rs](../../crates/eq-voice/src/lock.rs)): 등록한 목소리만 남깁니다. `extractor`가 즉시 판단하고, `judge`가 1초 안팎의 말을 화자 신경망으로 확인해 바로잡습니다.
3. **음색과 음량** ([finisher.rs](../../crates/eq-voice/src/finisher.rs)): 지연 없이 음색을 고르고 음량을 맞춥니다. 배운 값(`Learned`)은 같은 마이크의 다음 스트림에 이어 줍니다. 소음 제거 강도가 바뀌면 배경 크기를 다시 배웁니다.

오래 걸리는 일은 `helper` 스레드가 합니다. 오디오 스레드에서 큰 메모리를 해제하지 않도록 `Job::Discard`로 넘깁니다.

`process_recording`은 녹음 전체를 처리합니다. 시험용 재생과 음질 평가에 쓰고, 결과가 실시간과 같도록 보조 스레드의 답을 기다립니다.

## 신경망 추론 (nn/)

필요한 층만 직접 구현했습니다. 커널은 한 번 작성해 AVX-512, AVX2, 기본용으로 컴파일하고 실행할 때 고릅니다([isa.rs](../../crates/eq-voice/src/nn/isa.rs)). 커널을 고치면 모든 명령어 집합의 시험을 유지합니다. 정리 목적의 변경은 [지문 비교](../development/build-and-test.md#eq-voice-확인)로 출력이 같은지 확인합니다.

모델 출처와 라이선스는 [models/README.md](../../crates/eq-voice/models/README.md)에 있습니다.

## 플러그인과 주고받기

[stream.rs](../../crates/eq-bridge/src/stream.rs)가 블록을 보내고, 앱이 처리한 앞 블록을 받아 내보냅니다.

- **기다리는 시간은 한 블록(10ms)입니다.** 48kHz 마이크의 전체 지연은 40ms입니다. 10ms보다 짧은 블록을 쓰는 장치는 시간이 모자라므로 두 블록을 기다립니다.
- **한 블록을 더 기다렸으면 살렸을 블록이 1분 안에 두 개 나오면** 그 스트림이 끝날 때까지 한 블록을 더 기다립니다. 조금씩 계속 늦는 경우도 여기에 듭니다. 앱이 멈췄거나 필터를 다시 만드는 동안처럼 더 기다려도 소용없는 경우는 세지 않습니다.
- **늦은 동안에는** 앞 블록을 거꾸로 이어 8ms 동안 줄입니다. 원래 소리를 내보내면 소음이 새므로 쓰지 않습니다.
- **끊긴 횟수**(`MicStatus::gaps`)와 현재 지연은 설정 페이지의 '점검'에 나옵니다. `scripts/windows-hardware-test.sh measures_gaps`는 실제 신경망으로 끊김을 셉니다. 게임을 켜 놓고 돌리면 부하가 있을 때를 알 수 있습니다.

선행 참조(20ms)를 줄이면 음질이 크게 떨어집니다. 10ms를 줄였을 때 키보드 소음의 PESQ가 2.25에서 1.74로 낮아졌습니다.

## 앱 쪽 (eq-gui)

- [voice/live.rs](../../crates/eq-gui/src/voice/live.rs): 실행 중인 필터와 UI를 잇습니다. 신경망을 시작하지 못하면 마이크를 그대로 통과시킵니다.
- [voice/test.rs](../../crates/eq-gui/src/voice/test.rs): 5초 녹음으로 음량과 소음을 판정하고, 처리 전후를 들려줍니다. 권하는 해결책이 실제로 효과가 있을 때만 권합니다(`VoiceConfig::can_raise`).
- [voice/enrollment.rs](../../crates/eq-gui/src/voice/enrollment.rs): 목소리 등록. 쉬는 시간은 세지 않고, 여러 사람의 목소리가 섞이면 거절합니다.
- [app/microphone.rs](../../crates/eq-gui/src/app/microphone.rs): 상태(`MicState`)와 동작.

녹음은 메모리에만 두고 파일로 저장하지 않습니다. 세션에는 등록한 목소리의 `VoicePrint`가 저장됩니다.

가상 오디오 케이블은 쓰지 않습니다. Equalizer APO가 마이크 장치 안에서 처리하므로 Discord나 게임에서는 원래 마이크를 그대로 고르면 됩니다.
