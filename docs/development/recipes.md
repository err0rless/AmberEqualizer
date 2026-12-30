# 자주 하는 변경

파일을 찾는 출발점입니다. 완료 기준은 [빌드와 시험](build-and-test.md)에 있습니다.

## 저장되는 설정 추가

1. `Session`([model.rs](../../crates/eq-gui/src/model.rs))이나 그 안의 구조체에 필드와 기본값을 넣습니다. `Session`에는 구조체 전체에 `#[serde(default)]`가 있지만, 안쪽 구조체에는 없을 수 있습니다.
2. 화면은 `ui/`에서 값만 바꿉니다. 저장은 `settle`이 약 1초 뒤에 합니다.
3. 오디오에 영향을 주면 `Applied`와 `wanted()`([app/audio.rs](../../crates/eq-gui/src/app/audio.rs))에 넣습니다. 빠뜨리면 값이 바뀌어도 적용되지 않습니다.

## 시스템 기능 추가

1. `Backend` 트레이트([backend.rs](../../crates/eq-gui/src/backend.rs))에 함수를 추가합니다.
2. `backend/system.rs`에 실제 구현을, `backend/demo.rs`에 기록만 하는 구현과 `Log` 필드를 넣습니다.
3. [app/tests.rs](../../crates/eq-gui/src/app/tests.rs)에 시험을 추가합니다.

## 페이지 추가

1. [app.rs](../../crates/eq-gui/src/app.rs)의 `Page`에 추가합니다. `match`가 빠진 곳은 컴파일러가 알려 줍니다. 탭의 아이콘과 이름은 [app/views.rs](../../crates/eq-gui/src/app/views.rs)의 `PAGES`에 넣습니다.
2. `ui/`에 `View`를 받아 `Action`을 돌려주는 `show`를 만들고, `app/`에서 실행합니다. 내용은 `page::column` 안에 `group`으로 묶습니다([화면 디자인](design.md)).
3. 페이지를 떠날 때 끝나야 하는 일은 `leave_page`에 넣습니다.

## 기본 프리셋 추가

[preset.rs](../../crates/eq-core/src/preset.rs)의 `factory_presets()`에 추가합니다. 값은 [출처가 있는 것](../features/equalizer.md#기본-프리셋의-출처)만 쓰고, 설명을 ` · 출처`로 끝냅니다. `factory.*` ID는 세션과 게임 목록에 저장되므로 기존 ID를 바꾸거나 다른 뜻으로 다시 쓰지 않습니다. 프리셋을 뺄 때는 [games.rs](../../crates/eq-gui/src/games.rs)의 `RETIRED`에 대신 쓸 것을 적어 게임별 전환이 끊기지 않게 합니다. 라이선스는 `LICENSE-PRESETS.txt`와 '오픈 소스 정보'에도 넣습니다.

## 필터 매개변수 추가

`Band`에 필드를 더하면 다음을 모두 확인합니다.

- `sanitized()`와 저장 호환 ([profile.rs](../../crates/eq-core/src/profile.rs))
- 실시간 처리 ([processor.rs](../../crates/eq-core/src/processor.rs))
- 텍스트 내보내기와 가져오기 ([eq-core/apo.rs](../../crates/eq-core/src/apo.rs))
- Equalizer APO 설정 ([eq-audio/apo.rs](../../crates/eq-audio/src/apo.rs))
- 동적 조절점이면 플러그인 매개변수 ([dynamics.rs](../../crates/eq-bridge/src/dynamics.rs))
- 편집 화면과 그래프 (`ui/bands.rs`, `ui/graph.rs`)

중계 방식과 APO 방식의 결과가 같아야 합니다.

## 공유 메모리 변경

[protocol.rs](../../crates/eq-bridge/src/protocol.rs)의 배치나 의미를 바꾸면 `VERSION`을 올립니다. 메모리 이름에 들어가므로 서로 다른 버전의 앱과 DLL이 만나지 않습니다. 바꾼 뒤 `scripts/windows-hardware-test.sh plugin_exchanges`를 돌립니다.

## 신경망 교체

[convert.py](../../crates/eq-voice/models/convert.py)로 ONNX를 변환합니다. 저장된 목소리 등록 정보(`VoicePrint`)를 더 이상 쓸 수 없으면 다시 등록을 요구해야 합니다([config.rs](../../crates/eq-voice/src/config.rs)의 `readable_print`).
