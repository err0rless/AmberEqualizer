# 이퀄라이저와 프리셋

## 소리 처리 (eq-core)

- `Profile`은 전체 음량(`preamp_db`, `auto_preamp`), 작은 소리 키우기(`leveling`), 최대 20개의 `Band`로 이루어집니다.
- `auto_preamp`는 곡선의 최고점만큼 음량을 낮춰 클리핑을 막습니다. 동적으로 **줄이는** 조절점은 이 계산에서 빠지고, 동적으로 **키우는** 조절점은 포함됩니다. 큰 소리가 시작되는 순간에는 아직 커져 있기 때문입니다.
- `Processor`는 중계 방식에서 전체를 처리하고, `Dynamics`는 플러그인에서 동적 조절점만 처리합니다.
- 모든 변경은 부드럽게 이어져 클릭 소리가 나지 않아야 합니다. `NaN` 같은 잘못된 입력은 `remove_invalid`로 막습니다.

## 동적 조절점

`Band::threshold_db`가 있으면 주변 대역의 소리 크기에 따라 게인이 변합니다.

- 게인이 음수면 기준보다 **클 때만** 줄이고, 양수면 기준보다 **작을 때만** 키웁니다.
- 게인은 기준 위 12dB(게인이 크면 그 1.25배) 범위에서 서서히 변합니다. 큰 소리가 작은 소리보다 작아지는 일을 막습니다(`Band::share`).
- 크기는 [detector.rs](../../crates/eq-core/src/detector.rs)가 필터를 거치기 **전** 소리로 잽니다. 그래서 APO에서도 플러그인이 맨 앞에 옵니다.
- 화면의 실시간 표시는 `Follower`가 계산합니다. 실제 처리를 읽어 오는 것이 아닙니다.
- 플러그인이 없으면 일반 조절점으로 바뀌어 항상 적용됩니다.

## 작은 소리 키우기

[leveler.rs](../../crates/eq-core/src/leveler.rs)가 약 -12dB보다 작은 소리를 키우고 큰 소리는 그대로 둡니다. 키우는 양은 -40dB에서 가장 크고, -60dB보다 작은 소리는 잡음으로 보아 점점 덜 키웁니다. 큰 소리가 시작될 때 게인이 내려올 시간이 필요하므로 반드시 `Limiter`가 뒤따릅니다.

## 프리셋

- 기본 프리셋의 ID는 `factory.*`, 사용자 프리셋은 `user.<번호>`입니다. `factory.flat`은 '원래 소리'입니다.
- 사용자 ID는 다시 쓰지 않습니다. 게임이나 실행 취소 기록이 삭제된 ID를 가리킬 수 있어 `PresetLibrary::reserve`로 막습니다.
- 삭제는 실행 취소할 수 있고, 삭제해도 지금 들리는 소리는 바뀌지 않습니다.
- 게임이 실행 중일 때 그 게임의 프리셋을 조절해 새로 저장하면 새 프리셋이 그 게임에 지정됩니다.

### 기본 프리셋의 출처

값을 직접 지어내지 않고 널리 쓰이는 것을 옮깁니다. 추가하거나 바꿀 때도 출처가 있는 값만 넣고, 설명 끝에 출처를 적습니다. 설명은 고른 프리셋의 이름 아래와 목록의 도움말에 보이고, 라이선스는 앱의 '오픈 소스 정보'에 있습니다.

| 출처 | 프리셋 | 옮긴 방법 |
| --- | --- | --- |
| Winamp([Webamp](https://github.com/captbaritone/webamp)의 `builtin.json`, MIT) | 풀 베이스, 팝, 록, 일렉트로닉(Techno), 댄스, 클럽, 파티, 레게, 클래식, 라이브 | 원본은 필터가 아니라 ±12dB 곡선의 점 10개. 조절점 8개로 근사했고 차이는 대부분 1dB 이내, 댄스와 파티의 최고음만 약 2dB |
| Ziyad Nazem의 Perfect EQ와 Boosted([EasyEffects-Presets](https://github.com/JackHack96/EasyEffects-Presets), MIT) | 퍼펙트 EQ, 베이스 부스트(Boosted) | 값 그대로 |
| [Fone FPS](https://github.com/unkdevv/fone-fps)의 `src/apo.rs`(2026-12-31, MIT) | 발소리 강조(Footsteps), 경쟁전(Competitive), 폭발음 줄이기(Anti-explosion), 음성 채팅(Voice) | 원본은 `GraphicEQ` 곡선의 점 10개. 조절점 10개로 근사했고 차이는 0.5dB 이내 |
| [Sound Deck](https://github.com/Pnipper/sound-deck)의 `sounddeck.py`(2026-12-31, MIT) | 배틀로얄(Battle Royale) | 필터 값 그대로 |

**공개 라이선스가 있는 값만 넣습니다.** 한때 SteelSeries Sonar의 값을 썼지만 배포를 허락하는 라이선스가 없어 뺐습니다. 커뮤니티에 공유된 값도 라이선스가 없으면 마찬가지입니다. 게임용 두 출처는 라이선스가 분명해서 골랐을 뿐, 널리 쓰인다고 확인된 것은 아닙니다. 오버워치나 배틀그라운드 전용으로 공개된 값은 찾지 못했습니다.

## 가져오기와 내보내기

[apo.rs](../../crates/eq-core/src/apo.rs)가 Equalizer APO와 AutoEq의 `ParametricEQ.txt` 형식을 읽고 씁니다.

- 표현할 수 없는 줄은 `skipped`, 범위를 넘어 잘린 값은 `limited`로 세어 사용자에게 알립니다. 조용히 버리지 않습니다.
- 작은 소리 키우기와 동적 기준은 형식에 없으므로 `# Leveling:`, `# Threshold:` 주석으로 저장합니다.
- `kHz`는 Equalizer APO에 없는 단위라 건너뜁니다. 쉼표가 소수점인지 천 단위 구분인지는 파일 전체를 보고 정합니다.
