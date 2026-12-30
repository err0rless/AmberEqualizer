# 구조

## 크레이트

의존 방향은 위에서 아래입니다. 거꾸로 의존하지 않습니다.

```
eq-gui ──┬─► eq-audio ──► eq-bridge ──► eq-core
         ├─► eq-voice ────────────────► eq-core
         └─► eq-core
```

| 크레이트 | 역할 | 플랫폼 |
| --- | --- | --- |
| [eq-core](../crates/eq-core/src/lib.rs) | 필터, 동적 필터, 리미터, 프리셋, APO 텍스트 형식, 게임 소리 측정 | 무관 |
| [eq-audio](../crates/eq-audio/src/lib.rs) | WASAPI, Equalizer APO 설정 파일, 마이크 스레드, 프로그램별 음량 | 대부분 `cfg(windows)` |
| [eq-bridge](../crates/eq-bridge/src/lib.rs) | Equalizer APO가 `audiodg.exe` 안에 불러오는 VST2 플러그인 DLL과 공유 메모리 규약 | 공유 메모리만 Windows |
| [eq-voice](../crates/eq-voice/src/lib.rs) | 마이크 소음 제거, 화자 구분, 음색·음량 보정. 자체 SIMD 신경망 추론 | 무관 |
| [eq-gui](../crates/eq-gui/src/main.rs) | egui 화면, 트레이, 세션 저장. 실행 파일 `rust-eq` | Linux에서는 시연용 백엔드 |

`eq-bridge`는 DLL(`cdylib`)이면서 `eq-audio`가 쓰는 라이브러리(`rlib`)입니다. 빌드된 DLL은 [build.rs](../crates/eq-gui/build.rs)가 `rust-eq.exe`에 넣습니다. Windows가 작업 표시줄 메뉴와 탐색기에 보여 주는 아이콘과 이름도 함께 넣습니다. 둘 다 [logo.rs](../crates/eq-gui/src/logo.rs)에서 정합니다. 실행 파일의 아이콘은 언제나 기본 로고(`Logo::Gem`)입니다.

## 소리가 지나는 길

**출력, 기본 방식(APO).** 앱은 오디오를 만지지 않습니다. 설정을 `rust-eq.txt`로 쓰면 Equalizer APO가 Windows 오디오 엔진 안에서 적용합니다. 처리 순서는 다음과 같습니다.

1. 동적 조절점 (플러그인, 원래 소리의 크기를 기준으로 판단)
2. 전체 음량과 일반 필터 (Equalizer APO)
3. 작은 소리 키우기와 리미터 (플러그인, 켰을 때만)

**출력, 중계 방식(Relay).** `Engine`이 기본 출력을 캡처해 `eq_core::Processor`로 처리한 뒤 다른 장치로 재생합니다. Equalizer APO는 필요 없지만 지연이 생깁니다.

**마이크.** `audiodg.exe` 안의 플러그인이 샘플을 공유 메모리로 넘기고, 앱의 `MicEngine`이 `VoiceFilter`로 처리해 돌려줍니다. 앱이 없으면 원래 소리가 그대로 통과합니다.

## 스레드

| 스레드 | 위치 | 하는 일 |
| --- | --- | --- |
| UI | eq-gui `App::show` | 상태의 유일한 소유자. 매 프레임 한 번 실행 |
| `eq-tray` | [tray.rs](../crates/eq-gui/src/tray.rs) | 트레이 아이콘. 창이 숨겨진 동안 0.5초마다 UI를 깨움 |
| `eq-mic` | [mic/service.rs](../crates/eq-audio/src/mic/service.rs) | 마이크 처리 |
| `eq-mixer` | [mixer.rs](../crates/eq-audio/src/mixer.rs) | 프로그램별 음량 조회와 변경 |
| 오디오 엔진 | [engine.rs](../crates/eq-audio/src/engine.rs) | 출력 감시 또는 중계 |
| 음성 보조 | [helper.rs](../crates/eq-voice/src/helper.rs) | 목소리 등록 준비, 화자 비교처럼 오디오 스레드를 막을 작업 |

실시간 경로(`Processor::process`, 플러그인의 `process`, `VoiceProcessor::process`)에서는 다른 스레드를 기다리거나 파일을 읽고 쓰지 않습니다.

## 화면 프로그램

- [model.rs](../crates/eq-gui/src/model.rs): UI 없는 상태와 규칙. `Session`이 저장되는 모든 설정이고, 실행 취소는 `Snapshot`(프로필과 프리셋)에만 적용됩니다. 장치별 소리는 [outputs.rs](../crates/eq-gui/src/outputs.rs)가 나눠 보관합니다.
- [backend.rs](../crates/eq-gui/src/backend.rs): UI와 시스템 사이의 `Backend` 트레이트. 실제 구현은 `backend/system.rs`, 시험과 Linux용은 `backend/demo.rs`입니다.
- [app.rs](../crates/eq-gui/src/app.rs)와 `app/`: 둘을 잇는 `App`. 주제별 파일이 `impl App`을 나눠 갖습니다.
- `ui/`: 그리기만 합니다. 상태를 `View`로 받아 `Action`을 돌려주고, 실행은 `app/`이 합니다. 배치와 움직임은 [화면 디자인](development/design.md)에 있습니다.

`App::show`의 한 프레임 순서입니다.

1. 트레이 명령, 장치와 상태, 창 닫기 처리
2. 듣는 장치에 맞는 소리, 게임 감지, 프로그램별 음량, 녹음·점검·측정 갱신
3. 창이 보이면 `draw`
4. `leave_page`, `settle`(실행 취소 단계 확정과 저장)
5. `sync_audio`: 세션이 요구하는 상태 `wanted()`를 마지막으로 적용한 `Applied`와 비교해, 다를 때만 적용

UI 코드는 `session`의 값만 바꾸면 됩니다. 오디오를 직접 호출하지 말고 `sync_audio`가 반영하게 합니다.

`draw`는 페이지, 아래 막대, 대화상자, 알림 순서로 그립니다. 뒤에 그리는 유리에는 앞에 그린 것이 비치므로 순서가 중요합니다.

창이 숨겨지면 `draw`를 뺀 나머지만 실행됩니다. 창이 없어도 동작해야 하는 일은 `draw` 안에 넣지 않습니다.

## 파일과 환경 변수

| 위치 | 내용 |
| --- | --- |
| `%APPDATA%\rust-eq\session.json` | `Session` |
| `%APPDATA%\rust-eq\presets.json` | 사용자 프리셋 |
| `%ProgramData%\rust-eq\eq-bridge-<해시>.dll` | 플러그인. 불러온 DLL은 잠기므로 내용이 바뀌면 이름도 바뀜 |
| Equalizer APO 설정 폴더의 `rust-eq.txt` | 앱이 소유하는 유일한 APO 파일 |
| 같은 폴더의 `config.txt` | `Include: rust-eq.txt` 한 줄만 추가. 처음 수정하기 전에 `config.txt.rust-eq.bak`으로 백업 |

| 환경 변수 | 용도 |
| --- | --- |
| `RUST_EQ_DATA` | 설정 폴더를 바꾸고, 설치된 앱과 별개의 인스턴스로 실행 |
| `RUST_EQ_APO_CONFIG` | APO 설정 폴더를 바꿈. 실제 설정을 건드리지 않는 시험에 필수 |
| `RUST_EQ_BRIDGE` | 빌드할 때 exe에 넣을 플러그인 DLL의 경로 |
| `RUST_EQ_PLUGIN`, `RUST_EQ_BRIDGE_TEST` | 하드웨어 시험용. `windows-hardware-test.sh`가 설정함 |

저장된 JSON과의 호환을 지킵니다. 새 필드에는 `#[serde(default)]`가 필요하고, 읽지 못한 파일은 덮어쓰지 않습니다([storage.rs](../crates/eq-core/src/storage.rs), `Model::unread`).
