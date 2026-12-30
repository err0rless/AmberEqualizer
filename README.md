# AmberEQ

Windows용 게임·음악 이퀄라이저입니다. 게임을 켜면 그 게임의 프리셋으로 바꾸고, 게임의 발소리와 총소리를 재서 프리셋 값을 제안합니다. 폭발음처럼 큰 소리가 날 때만 줄이는 필터가 있고, 프로그램별 음량을 게임마다 따로 기억합니다. 헤드폰과 스피커에 서로 다른 소리를 정할 수 있습니다. 마이크 소음 제거와 내 목소리만 전달하는 기능을 포함합니다. 창을 닫으면 작업 표시줄 오른쪽의 아이콘으로 남습니다.

## 구성

| 크레이트 | 역할 |
| --- | --- |
| `eq-core` | 필터, 소리에 따라 바뀌는 필터, 리미터, 작은 소리 키우기, 프리셋, Equalizer APO 텍스트 형식 |
| `eq-audio` | WASAPI 입출력, Equalizer APO 설정 파일, 마이크 처리 스레드 |
| `eq-bridge` | Equalizer APO가 오디오 엔진 안에서 불러오는 플러그인 DLL |
| `eq-voice` | 소음 제거, 화자 구분, 음색·음량 보정, 마이크 상태 판정 |
| `eq-gui` | 화면 (`rust-eq.exe`) |

소리는 Equalizer APO를 통해 지연 없이 보정합니다. 마이크는 DLL이 공유 메모리로 앱에 넘기고, 앱이 처리한 소리를 되돌려 받습니다. 앱을 종료하면 마이크 소리는 그대로 통과합니다.

## 빌드 (WSL)

Visual Studio C++ 도구와 Windows SDK가 Windows에 설치되어 있어야 합니다.

```sh
rustup target add x86_64-pc-windows-msvc
scripts/build-windows.sh              # dist/rust-eq.exe
cargo test                            # 플랫폼과 무관한 테스트
scripts/windows-hardware-test.sh plugin_exchanges   # 실제 DLL 시험
scripts/windows-dev-run.sh --fresh    # 별도 설정으로 시험 실행
```

## 파일

- 설정과 프리셋: `%APPDATA%\rust-eq`
- 플러그인: `%ProgramData%\rust-eq`
- Equalizer APO 설정 폴더의 `rust-eq.txt`, 그리고 `config.txt` 첫 줄의 `Include: rust-eq.txt`. 처음 수정하기 전에 `config.txt.rust-eq.bak`으로 백업합니다.

## 개발 문서

구조, 시험 방법, 기능별 설명은 [AGENTS.md](AGENTS.md)에서 시작합니다.

## 오픈 소스

음성 처리에는 다른 사람들이 공개한 신경망(DPDFNet, VoxLock Attunz, ECAPA-TDNN)을 변환해 씁니다. 출처와 라이선스는 [crates/eq-voice/models/README.md](crates/eq-voice/models/README.md)와 앱의 '오픈 소스 정보'에 있습니다. 기본 프리셋도 널리 쓰이는 값을 옮긴 것이고, 출처는 [docs/features/equalizer.md](docs/features/equalizer.md#기본-프리셋의-출처)에 있습니다. 글꼴은 Pretendard(SIL OFL 1.1)입니다.
