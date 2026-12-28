# 음악에 고개 까딱 (R38)

**공유 코어, Windows 셸, Android 셸에 구현·확인됐다.** 요청과 사용자 결정은 [`requests.md`](requests.md) R38. macOS 셸 배선만
남아 있다.

## 1. 원칙 — 코어는 "재생 중"이라는 사실만 받는다

**소리를 듣지 않는다(사용자 의견 2026-12-28).** 셸은 자기 OS가 알려 주는 "뭔가 재생 중이다 / 멈췄다"만 코어에 넘기고, 언제 까딱일지는 전부
코어가 정한다. 그래야 폰에서도 같은 코드가 돈다. 첫 제안은 소리 크기에서 박자를 뽑는 것이었고, 그 기록은 6절이다.

| | 무엇이 알려 주나 | 권한 | 확인한 정도 |
|---|---|---|---|
| Windows | 미디어 재생 정보(SMTC, `GlobalSystemMediaTransportControlsSessionManager`)의 Playing / Paused. 바뀔 때 알려 주는 이벤트가 있다 | 없다 | **쟀다** (2절 · 실사용 녹화 확인) |
| Android | `AudioManager.registerAudioPlaybackCallback` · `activePlaybackConfigurations` (`USAGE_MEDIA` · `CONTENT_TYPE_MOVIE` 분류) | 없다. 제목까지 읽는 `getActiveSessions`는 알림 접근 권한이 들어 안 쓴다 | **쟀다** (API 37 에뮬레이터 실측) |
| macOS | 못 정했다. 시스템의 "지금 재생 중"은 15.4부터 다른 앱에 막혔다고 여러 개발자가 적었다 | — | 맥에서 알아본다 |

**제목 · 가수 · 어느 앱인지는 읽지 않는다.** 까딱이는 데 쓸 데가 없다.

## 2. Windows가 실제로 알려 주는 것 (2026-12-28)

임시 크롬으로 틀어 놓고 SMTC와 "화면 끄지 마"(`rust/roamling-win/src/platform.rs` `keeps_display_on`)를 함께 읽었다.

| 튼 것 | SMTC | 화면 끄지 마 |
|---|---|---|
| 유튜브 노래, 탭이 앞에 | Playing · Music | 켜짐 |
| 유튜브 노래, 다른 탭을 볼 때 | Playing · Music | **꺼짐** |
| 유튜브 강연 (앞 광고가 나오던 중), 탭이 앞에 | Playing · Music | 켜짐 |
| 같은 것, 다른 탭을 볼 때 | Playing · Music | 꺼짐 |
| 소리만 있는 페이지 | Playing · Music | **꺼짐** |
| 그것을 멈춤 | Paused · Music | 꺼짐 |
| 화상통화 (크롬 안의 WebRTC 시험 페이지) | **아무것도 없음** | 켜짐 |

- **"재생 중인데 화면은 안 붙잡는다" = 듣고 있다.** 보고 있는 영상은 지금 있는 비키기(R35 · R36)의 몫이고, 이 둘은 겹치지 않는다.
- **음악인지 말인지는 안 알려 준다.** 크롬은 무엇이든 "음악"이라고 적는다([`protected-video.md`](protected-video.md)). 팟캐스트나 강연을 소리만
  틀어 두면 그때도 까딱인다.
- **화상통화는 여기 안 잡힌다.** 줌 · 팀즈 같은 앱과 게임은 재지 않았다.

## 3. 흐름

```text
셸: 재생 중? ─▶ 코어: 화면을 붙잡는 것이 없다 ─▶ 5초 이어진다 ─▶ 앉아 쉬는 중이면 까딱 (15초쯤) ─▶ idle ─▶ 몇 분 뒤 또 한 번
                                                                        └─ 멈추면 하던 박까지만 하고 idle
```

- **앉아 쉬는 중(`idle`)일 때만이다.** agent가 일하거나 사용자를 부를 때, 일하는 앱 옆에 있을 때, 자거나 걷거나 잡혔을 때는 안 한다. 하던 중이라도
  그런 일이 오면 바로 멈춘다.
- **5초를 기다리는 것**은 알림음이나 잠깐 넘겨 보는 것에 움찔하지 않으려는 것이다.
- **코어의 입구는 하나다.** `PetRuntime::note_media(is_playing, is_watched)`(`rust/roamling-core/src/pet_runtime/music.rs`),
  UniFFI 바인딩은 `PetLoop::note_media(is_playing, is_watched)`(`rust/roamling-core/src/ffi/runtime.rs`).
  Windows 셸은 `roamling-win/src/media.rs`(`MediaWatch`, SMTC 이벤트 구독)가 갱신하는 재생 여부와 `platform::keeps_display_on()`을
  1초마다 함께 넘긴다(`roamling-win/src/main.rs`). Android는 `AudioManager.registerAudioPlaybackCallback`에서 같은 함수를 부른다.
- **빠르기와 주기.** 2박 한 주기는 `timing::NOD_BEAT` = 1.48초(분당 약 81박 쿵-짝 강약 리듬, `rust/roamling-core/src/behavior.rs`), 한 번 타는 길이는
  10주기 = 14.8초(`NOD_SECONDS`), 그 뒤 3\~5분(`SHORTEST_REST_SECONDS`..`LONGEST_REST_SECONDS`) 쉬고 다시 한 번. 60초(`OVER_SECONDS`) 넘게
  끊기면 다음 재생을 새 시작으로 본다. 노래의 박자와는 맞추지 않는다.
- **메뉴와 설정.** 기본으로 켜져 있고, Windows 트레이 메뉴 `인식 → 음악에 고개 까딱`(`roamling-win/src/tray.rs` `CMD_NOD_TO_MUSIC`,
  `roamling-win/src/settings.rs` `NOD_TO_MUSIC`)에서 끌 수 있다. 끄면 `MediaWatch`를 내려 Windows에 묻지 않는다.

## 4. 그림

앉은 채 눈을 감고 웃으며 쿵-짝 강약으로 리듬을 탄다. 내장 보리의 확장 시트 8번째 줄(인덱스 128–135, 8프레임, 1.48초 루프,
`roamling-pet/src/lib.rs` · `MascotPetFactory.swift`). 미리보기는 `output/music-preview/groove-three-ways.gif`(미추적). 쌀과 외부 패키지는
`nod`가 `idle`을 빌려 가만히 앉아 있는다(`animation.rs` `borrows`).

## 5. 사용자 결정 (2026-12-28)

| | 가 | 나 | 결정 |
|---|---|---|---|
| 모양 | 앞으로 끄덕끄덕 | 좌우로 갸웃갸웃 | **가** — 갸웃은 이미 "나 좀 봐 줘"(승인 · 입력 대기)의 모양이다 |
| 얼마나 | 재생이 시작되면 15초쯤(14.56초), 그 뒤 3\~5분에 한 번씩 | 나오는 내내 | **가** — 일하며 몇 시간 틀어 두면 옆에서 계속 움직이는 것이 거슬린다. 박자가 어긋난 것도 덜 보인다 |
| 끄기 | 켜진 채로 두고 메뉴에 끄기 | 꺼진 채로 두기 | **가** — 권한이 들지 않는다 |

## 6. 안 쓰는 길 — 소리 크기에서 박자 뽑기

Windows의 `IAudioMeterInformation::GetPeakValue`를 1초에 100번 읽어 8초씩 계산해 봤다(2026-12-28). 북이 또렷한 노래는 빠르기가 맞았다
(Gangnam Style 132를 133, Dynamite 114를 113). 박자 점수는 그런 노래가 0.20~0.35, 말소리가 0.05~0.10인데 **발라드와 피아노가 0.10~0.17이라
말소리와 안 갈렸다.** 그래서 이 길은 잔잔한 음악에 가만히 있는다. 폰에서는 마이크 권한이 들고, 음악이 나오는 동안 계속 읽어야 한다.

박자를 맞추고 싶어지면 Windows에서만 덧붙일 수 있다 — 코어가 받는 것은 그대로 두고 빠르기 하나만 더 받으면 된다.
