# 출력 연결과 점검

## 두 가지 방식 (`OutputMethod`)

- **Apo(기본):** Equalizer APO가 필요하고 지연이 없습니다. 장치마다 `DeviceSelector.exe`로 한 번 설정해야 하고, 재부팅이 필요할 수 있습니다.
- **Relay:** Equalizer APO 없이 기본 출력을 캡처해 다른 장치로 재생합니다. 지연이 있고 출력 장치가 두 개 필요합니다. 앱을 끄면 듣는 장치에서 소리가 나지 않으므로 종료 전에 묻습니다.

## 장치별 소리

[outputs.rs](../../crates/eq-gui/src/outputs.rs)의 `Outputs`가 규칙입니다. 처음에는 모든 장치가 공통 소리를 쓰고, 출력 대화상자의 '이 장치만 따로 설정'을 켠 장치만 자기 소리를 갖습니다.

- `session.profile`과 `preset_id`는 언제나 **지금 듣는 장치**의 소리입니다. 다른 장치의 소리와 공통 소리는 `session.outputs`에 넣어 둡니다.
- 듣는 장치가 바뀌면 `Model::follow_output`이 둘을 맞바꿉니다. 이때 실행 취소 기록에서 편집은 지웁니다. 남기면 다른 장치의 소리가 돌아오기 때문입니다.
- 따로 설정을 끄면 공통 소리로 돌아가고, 다시 켜면 마지막에 쓰던 소리가 나옵니다.
- 장치는 GUID로 찾습니다. USB 단자를 바꾸면 GUID가 달라지므로, 저장된 장치가 없고 이름이 같으면 같은 장치로 봅니다. 둘이 동시에 연결된 적이 있으면 다른 장치로 기억합니다(`twins`).
- 이퀄라이저 켜기/끄기는 모든 장치에 공통입니다.

## Equalizer APO 설정 파일

[eq-audio/apo.rs](../../crates/eq-audio/src/apo.rs)의 `Setup`이 `rust-eq.txt`의 내용을 만듭니다.

- `If: stage != "capture"`로 감싸 마이크에 이퀄라이저가 걸리지 않게 합니다.
- 따로 설정한 장치가 있으면 `If: tolower(deviceGuid) == …`, `ElseIf`, `Else`로 나눕니다. 기본 출력이 아닌 장치로 나가는 소리와 앱이 꺼진 뒤에도 장치마다 맞는 소리가 적용됩니다. `Device:`는 '나머지 전부'를 표현할 수 없어 쓰지 않습니다.
- 헤드셋은 통화 중 8~16kHz로 동작합니다. 샘플레이트가 너무 낮은 필터는 불안정해지므로 `If: sampleRate`로 제외합니다.
- `Include` 줄은 `config.txt`의 맨 앞에 넣습니다. 위에 `Channel:`이나 `Device:`가 있으면 적용 범위가 좁아지기 때문입니다. 나머지 내용은 바이트 단위로 보존합니다.
- UTF-16으로 저장된 `config.txt`는 지원하지 않고 오류로 알립니다.
- 이퀄라이저와 마이크 처리를 모두 끄면 `rust-eq.txt`의 내용만 비웁니다. `Include` 줄은 남깁니다.
- **앱을 종료해도 이퀄라이저는 마지막 설정으로 계속 적용됩니다.** Equalizer APO가 파일을 읽기 때문입니다. 그래서 `on_exit`는 비교 듣기, 측정, 점검처럼 일시적인 상태를 끝낸 설정을 마지막으로 씁니다. 마이크는 앱이 없으면 원래 소리가 통과합니다.

`verify`는 약 5초마다 설정을 확인하고, 다른 프로그램이 파일이나 `Include` 줄을 지웠으면 복구합니다. 그래서 켜져 있는 동안에는 손으로 지워도 다시 생깁니다. 앱의 머리글이 있는 `rust-eq.txt`는 다른 Windows 사용자의 것일 수 있어 덮어쓰지 않습니다.

## 플러그인 (eq-bridge)

[vst.rs](../../crates/eq-bridge/src/vst.rs)는 Equalizer APO가 쓰는 VST 2.4의 일부만 구현합니다. 인스턴스가 할 일(`Role`)은 매개변수 이름으로 정합니다.

| 매개변수 | 역할 |
| --- | --- |
| `Mic` | 마이크를 앱과 교환 |
| `Level` | 작은 소리 키우기 |
| `Check` | 소리가 여기까지 온다는 사실을 앱에 알림 |
| `S0`, `F0`, `G0`, `Q0`, `T0`, `S1`… | 동적 조절점의 종류, 주파수, 게인, Q, 기준 |

- 이름은 8바이트 안에 들어가야 합니다.
- Equalizer APO는 설정이 바뀔 때 새 인스턴스와 이전 인스턴스를 잠시 함께 돌립니다. `Stream`과 `Member`가 이 상황과 여러 채널 쌍을 처리합니다.
- 공유 메모리에는 `audiodg.exe` 안에서만 연결합니다. Equalizer APO 편집기도 플러그인을 불러오기 때문입니다.
- 패닉은 `contain`이 막고, 그 인스턴스는 이후 소리를 그대로 통과시킵니다.

## 점검

설정 페이지의 '점검'은 [check.rs](../../crates/eq-gui/src/app/check.rs)에 있습니다. 무음을 3초 재생하면서 `Check` 인스턴스가 신호를 보내는지 보고, `Facts`로 다음을 찾습니다.

- 오디오 향상이 꺼진 장치, 음량 균등화
- 이퀄라이저가 없는 장치로 소리를 내는 프로그램
- Equalizer APO에 있는 다른 설정

결과는 [finding.rs](../../crates/eq-gui/src/finding.rs)의 `Finding`과 `Remedy`로 나타냅니다. 페이지 위의 상시 안내는 [notices.rs](../../crates/eq-gui/src/app/notices.rs)가 만듭니다.
