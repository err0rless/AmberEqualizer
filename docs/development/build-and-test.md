# 빌드와 시험

WSL에서 개발하고 Windows용으로 교차 빌드합니다. Windows에 Visual Studio C++ 도구와 Windows SDK가 있어야 합니다.

## 명령

| 목적 | 명령 |
| --- | --- |
| 형식 | `cargo fmt` |
| Linux 검사 | `cargo clippy --workspace --all-targets -- -D warnings` |
| Linux 시험 | `cargo test --workspace` |
| Windows 검사 | `scripts/windows-cargo.sh clippy -p eq-gui -p eq-audio -p eq-bridge --all-targets -- -D warnings` |
| 배포 파일 | `scripts/build-windows.sh` (`dist/rust-eq.exe`) |
| 시험 실행 | `scripts/windows-dev-run.sh [--fresh]` |
| 화면 캡처 | `scripts/windows-shot.sh 이름 "동작"` |
| 창 없이 그리기 | `cargo test -p eq-gui pictures::pictures -- --ignored` ([사용법](#창-없이-그리기)) |
| 하드웨어 시험 | `scripts/windows-hardware-test.sh 시험이름` |

`eq-audio`, `tray.rs`, `platform.rs`, `backend/system.rs`는 대부분 `cfg(windows)`입니다. Linux 검사만 통과했다면 이 코드는 컴파일조차 되지 않은 것입니다. 고쳤다면 Windows 검사까지 돌립니다.

Linux와 Windows 빌드는 대상 폴더가 달라(`target`, `target/windows`) 동시에 돌릴 수 있습니다.

`build-windows.sh`는 플러그인을 먼저 빌드해 exe에 넣습니다. `windows-cargo.sh build -p eq-gui`만 쓰면 플러그인 없는 exe가 나오고, 마이크·동적 조절점·작은 소리 키우기가 동작하지 않습니다.

## 완료 기준

1. `cargo fmt`, Linux clippy, 관련 크레이트의 시험이 통과합니다.
2. Windows 전용 코드를 고쳤다면 Windows clippy와 관련 하드웨어 시험이 통과합니다.
3. 화면을 고쳤다면 기본 크기와 최소 크기에서 캡처해 직접 봅니다.
4. 트레이나 종료를 고쳤다면 **창을 숨긴 상태**에서도 시험합니다. 숨긴 창은 그려지지 않아 다르게 동작합니다.
5. `eq-voice`를 정리만 했다면 출력이 비트 단위로 같아야 합니다(아래).
6. 확인하지 못한 것은 확인하지 못했다고 적습니다.

## 시험의 종류

- **단위 시험:** 각 파일의 `mod tests`.
- **화면 시험:** [app/tests.rs](../../crates/eq-gui/src/app/tests.rs). `egui_kittest`로 `App` 전체를 움직이고, `DemoBackend`의 `Log`로 시스템에 무엇을 요청했는지 확인합니다. 화면 동작을 바꾸면 여기에 시험을 추가합니다. 움직임은 [tests/motion.rs](../../crates/eq-gui/src/app/tests/motion.rs), 유리는 [tests/glass.rs](../../crates/eq-gui/src/app/tests/glass.rs)에 있습니다. 유리 시험은 EGL이 없으면 건너뜁니다.
- **하드웨어 시험:** `#[ignore]`가 붙은 `eq-audio` 시험. 장치를 쓰거나 작은 소리를 재생하므로 이름을 지정해 필요한 것만 돌립니다.

| 하드웨어 시험 | 확인하는 것 |
| --- | --- |
| `plugin_exchanges` | 실제 DLL과 앱 사이의 마이크 교환. 오디오 장치는 쓰지 않음 |
| `measures_gaps` | 실제 신경망으로 처리할 때 마이크가 끊기는 횟수. 기본 10초, `RUST_EQ_SECONDS`로 바꿈 |
| `the_volume_of_a_program` | 프로그램별 음량 변경 |
| `only_the_sound_of` | 한 프로그램의 소리만 녹음 |
| `relay_applies_the_curve` | 중계 방식. 출력 장치 두 개 필요 |

## 화면 확인

`windows-dev-run.sh`는 `%TEMP%\rust-eq-dev`에서 별도 설정과 가짜 APO 폴더로 실행하므로 사용자의 설정을 건드리지 않습니다. `windows-shot.sh`는 이 인스턴스만 조작하고 캡처하며, 사용자의 커서를 움직이지 않습니다.

```sh
scripts/windows-shot.sh volume "click 777 1110; wait 900"
scripts/windows-shot.sh small "click 735 900; wait 900" -Width 1492 -Height 1016
```

- 동작: `move`, `click`, `rclick`, `dbl`, `drag`, `wheel`, `key`, `text`, `focus`, `wait`. 자세한 것은 [windows-shot.ps1](../../scripts/windows-shot.ps1)에 있습니다.
- 좌표는 창 안쪽의 실제 픽셀이라 화면 배율에 따라 달라집니다. 위 예시는 배율 150% 기준이고, `1492x1016`이 최소 창 크기입니다.
- 탭은 창 아래에서 60픽셀 위에 있습니다. 가운데 탭(마이크)이 창의 가운데이고, 탭 사이는 108픽셀입니다.
- 캡처 이미지는 테두리를 포함합니다. 이 배율에서는 이미지 좌표에서 (11, 45)를 빼면 클릭 좌표가 됩니다.

Linux에서 `cargo run -p eq-gui`를 실행하면 시연용 백엔드로 화면만 볼 수 있습니다.

### 창 없이 그리기

[tests/pictures.rs](../../crates/eq-gui/src/app/tests/pictures.rs)는 Linux에서 창을 띄우지 않고 화면을 PNG로 저장합니다. 유리도 실제와 같은 셰이더로 그립니다. 사용자가 컴퓨터를 쓰는 중이거나, 오류와 측정처럼 만들기 어려운 상태를 볼 때 씁니다. libEGL이 필요합니다.

```sh
RUST_EQ_SHOTS=/tmp/shots RUST_EQ_SYSTEM=apo,long RUST_EQ_SIZE=980x640 \
RUST_EQ_SCRIPT="run 60; shot sound; click 음량; run 4; shot turning; run 60; shot volume" \
    cargo test -p eq-gui pictures::pictures -- --ignored
```

- 동작: `page 이름`, `click 이름`, `hover 이름`, `focus 이름`, `preset 이름`, `menu 이름`(오른쪽 클릭), `menu preset 이름`, `move`, `press`, `release`, `drag`, `double`(좌표), `wheel`, `key`, `text`, `gone`(포인터가 나감), `close`(창 닫기), `run 프레임`, `wait 밀리초`, `shot 이름`. 이름은 화면 낭독기가 읽는 이름입니다.
- 움직임이 끝나려면 `run 60`이면 충분합니다. 짧게 나누면 전환하는 중간을 볼 수 있습니다.
- `RUST_EQ_SYSTEM`은 시스템의 상태를 쉼표로 이은 것입니다: `apo`(Equalizer APO가 적용됨), `missing`(설치되지 않음), `broken`(오류), `long`(긴 장치 이름), `english`(영어 화면), `empty`(소리 내는 프로그램 없음), `call`(통화 중), `game`(게임 실행 중).
- `RUST_EQ_SCALE`은 배율이고 기본값은 1.5입니다.
- 같은 파일의 `time_for_a_frame`은 한 프레임을 계산하는 시간을 잽니다. `--release`로 돌립니다.

README의 그림(`docs/images`)도 이 방법으로 그립니다. 화면이 눈에 띄게 바뀌면 `CHROME=크롬경로 scripts/render-screenshots.sh`로 다시 만듭니다.

그래픽 드라이버와 창 테두리는 Windows와 다릅니다. 마지막에는 실제 창에서도 확인합니다.

## eq-voice 확인

음질에 영향이 없어야 하는 변경은 전후의 지문을 비교합니다. 같은 컴퓨터에서 비교해야 합니다.

```sh
cargo run --release -p eq-voice --example fingerprint
```

속도는 `--example speed`로 잽니다. 음질이 달라지는 변경은 [eval](../../crates/eq-voice/eval)로 점수를 비교합니다. `fetch.sh`로 자료를 받고(약 12GB, 평가용으로만 허용된 자료 포함), `make_scenes.py`로 장면을 만들고, `--example enhance`로 처리한 뒤 `measure.py`로 채점합니다. 자료와 결과는 저장소에 넣지 않습니다. 결과까지 합치면 100GB를 넘을 수 있으니 끝나면 지웁니다.
