# 규칙

## 커밋

- Conventional Commits 형식의 영어 **제목만** 씁니다. 본문과 꼬리말은 넣지 않습니다.
- 어떤 AI 에이전트로 작업했든 에이전트를 공동 작성자로 올리지 않습니다. 커밋에는 `Co-Authored-By`를, PR에는 "Generated with …" 같은 생성 문구를 넣지 않습니다. 도구가 기본으로 붙이거나 붙이라고 안내해도 뺍니다.
- 범위는 크레이트 이름입니다: `core`, `audio`, `bridge`, `voice`, `gui`. 여러 곳에 걸치면 생략합니다.
- 예: `fix(audio): repair the setup of Equalizer APO when something else changes it`
- 원격 저장소는 `git@github.com:err0rless/AmberEqualizer.git`(`origin`)입니다. 푸시는 사용자가 요청할 때만 합니다. 큰 작업은 단계마다 시험한 뒤 나눠 커밋합니다.

## 코드

- 코드, 주석, 시험 이름은 영어, 문서는 한국어입니다. `README.md`만 영어입니다.
- 화면 문구는 한국어와 영어를 한자리에 씁니다: `tr("저장", "Save")`, 값을 넣을 때는 `tr!("{n}개", "{n} items")`([lang.rs](../../crates/eq-core/src/lang.rs)). `const`에는 넣을 수 없으므로 함수로 만듭니다. 한쪽을 고치면 다른 쪽도 고칩니다.
- 주석은 코드가 말하지 못하는 이유를 적습니다. 파일의 역할은 첫머리의 `//!`에 적습니다.
- 시험 이름은 지켜야 할 동작을 문장으로 씁니다: `a_game_without_its_preset_still_counts`.
- `unsafe`에는 `// SAFETY:` 주석을 답니다. `unsafe_op_in_unsafe_fn`은 오류입니다.
- 매개변수의 범위는 [profile.rs](../../crates/eq-core/src/profile.rs)의 `ranges` 한 곳에 둡니다. 밖에서 들어온 값은 `sanitized()`를 거칩니다.
- Rust 1.89, edition 2024입니다. 도구 버전은 요청 없이 올리지 않습니다.
- 새 의존성은 꼭 필요할 때만 추가합니다. `windows` 크레이트의 기능은 쓰는 것만 켭니다.

## 화면

배치, 유리, 움직임의 규칙은 [화면 디자인](design.md)에 있습니다.

- 어두운 회색 바탕에 주황 강조색입니다. 색과 글꼴은 [theme.rs](../../crates/eq-gui/src/theme.rs)에만 정의합니다.
- 버튼, 스위치, 슬라이더는 [widgets.rs](../../crates/eq-gui/src/ui/widgets.rs), 묶음과 행은 [page.rs](../../crates/eq-gui/src/ui/page.rs)의 것을 씁니다.
- 문구는 쉬운 존댓말로 짧게 씁니다. 영어도 쉬운 낱말로 짧게 쓰고, 단추와 제목은 첫 글자만 대문자로 씁니다. 이름 뒤에는 '을/를', '으로/로'처럼 받침에 따라 바뀌는 조사가 오지 않게 씁니다. 무엇이 문제인지와 사용자가 할 일을 적고, 해결할 수 있으면 `Remedy` 버튼을 붙입니다.
- 실행 취소할 수 있는 일은 확인 창 대신 알림의 '실행 취소'로 처리합니다.
- 두 언어 모두에서, 긴 장치 이름과 프리셋 이름이 최소 창 크기에서도 잘리지 않거나 줄임표로 끝나는지 봅니다.
- 창이 보이지 않거나 조용할 때는 다시 그리는 횟수를 줄입니다. 게임이 GPU를 씁니다. 움직임도 끝나면 멈춰야 합니다.

## 지켜야 할 선

- **사용자의 앱과 설정:** 시험은 `RUST_EQ_DATA`와 `RUST_EQ_APO_CONFIG`를 지정한 별도 인스턴스로만 합니다. 실제 Equalizer APO 설정, 설치된 앱, 직접 시작하지 않은 프로그램은 요청 없이 건드리지 않습니다.
- **마이크와 스피커:** 필요 없이 사용자의 마이크를 녹음하거나 들리는 소리를 재생하지 않습니다.
- **게임:** 게임 프로세스를 열거나, 주입하거나, 메모리를 읽는 기능은 넣지 않습니다. 안티치트에 대해 "안전하다", "허용된다"고 쓰지 않습니다. 확인할 수 없는 말입니다.
- **오디오 엔진:** `eq-bridge`는 `audiodg.exe` 안에서 돌아갑니다. 여기서 난 오류는 PC 전체의 소리를 끊으므로 패닉을 밖으로 내보내지 않고, 무거운 계산은 앱에서 합니다.
- **라이선스:** 저장소는 MIT([LICENSE](../../LICENSE))입니다. 신경망을 바꾸면 [models/README.md](../../crates/eq-voice/models/README.md)를, 기본 프리셋의 출처를 바꾸면 [LICENSE-PRESETS.txt](../../crates/eq-gui/assets/LICENSE-PRESETS.txt)를 앱의 '오픈 소스 정보'와 함께 고칩니다.
