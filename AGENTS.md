# AmberEQ

화면에 보이는 이름은 AmberEQ이고, 저장소·실행 파일·폴더·레지스트리 이름은 `rust-eq`입니다. 뒤의 것을 바꾸면 쓰던 설정과 자동 시작을 잃습니다.

Windows용 게임·음악 이퀄라이저입니다. Rust와 egui로 만들고, WSL에서 개발해 Windows용으로 교차 빌드합니다. 이 문서는 [docs/](docs)의 지도입니다. 작업에 필요한 문서만 골라 읽습니다.

## 문서 지도

| 문서 | 언제 읽나 |
| --- | --- |
| [docs/architecture.md](docs/architecture.md) | 처음이거나 여러 크레이트를 고칠 때: 소리가 지나는 길, 스레드, 프레임 순서, 파일, 환경 변수 |
| [docs/known-issues.md](docs/known-issues.md) | 버그를 조사하거나 할 일을 고를 때: 미확인 항목과 일부러 남긴 한계 |
| **개발** | |
| [docs/development/build-and-test.md](docs/development/build-and-test.md) | 코드를 고칠 때마다: 명령, 완료 기준, 화면 캡처, 하드웨어 시험 |
| [docs/development/conventions.md](docs/development/conventions.md) | 코드를 고칠 때마다: 커밋, 코드, 화면 문구, 넘지 말아야 할 선 |
| [docs/development/design.md](docs/development/design.md) | 화면을 고칠 때: 배치, 유리, 움직임, 컨트롤 |
| [docs/development/recipes.md](docs/development/recipes.md) | 설정, 페이지, 프리셋, 필터 매개변수, 플러그인 규약을 추가하거나 바꿀 때 |
| **기능** | |
| [docs/features/equalizer.md](docs/features/equalizer.md) | 필터, 동적 조절점, 작은 소리 키우기, 프리셋, 가져오기 |
| [docs/features/output.md](docs/features/output.md) | Equalizer APO 연결, 중계 방식, 장치별 소리, 플러그인 DLL, 점검 |
| [docs/features/games.md](docs/features/games.md) | 게임별 자동 전환, 게임 소리 측정 |
| [docs/features/volume.md](docs/features/volume.md) | 프로그램별 음량, 통화할 때 줄이기 |
| [docs/features/microphone.md](docs/features/microphone.md) | 소음 제거, 내 목소리만, 음색과 음량, 신경망 추론 |
| [docs/features/background.md](docs/features/background.md) | 트레이, 자동 시작, 종료, 언어, 로고 |

사용자를 위한 소개는 [README.md](README.md)에 있습니다.

## 항상 지킬 것

- 커밋은 Conventional Commits 영어 제목만 씁니다. 본문과 꼬리말은 넣지 않습니다. AI 에이전트를 공동 작성자로 올리거나 생성 문구를 넣지 않습니다. 커밋과 PR 모두, 모든 에이전트에 해당합니다.
- 커밋 전에 `cargo fmt`, clippy(`-D warnings`), 관련 시험을 통과시킵니다. `cfg(windows)` 코드는 Linux에서 컴파일되지 않으므로 `scripts/windows-cargo.sh clippy`까지 돌립니다.
- Windows 시험은 `scripts/windows-dev-run.sh`의 별도 인스턴스로만 합니다. 사용자의 설치본, 실제 Equalizer APO 설정, 직접 시작하지 않은 프로그램은 요청 없이 건드리지 않습니다.
- 실시간 오디오 경로에서는 기다리거나 파일을 읽고 쓰지 않습니다. `eq-bridge`의 패닉은 밖으로 나가면 안 됩니다.
- 화면 문구는 한국어와 영어를 함께 씁니다.
- 동작이 바뀌면 같은 커밋에서 관련 문서도 고칩니다.
