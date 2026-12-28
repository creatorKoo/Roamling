# Behavior flow: 어떤 상황에 어떤 그림이 뜨는가

`docs/architecture.md`는 모듈 경계를, `docs/pets.md`는 capability와 패키지 사이의 간격을,
`docs/art/mochi-sheet.md`는 지금 시트에 무엇이 그려져 있는지를 다룬다. 이 문서는 그것들을 **시간 순서로 이어 붙인 것**이다 — 펫이 idle에서 시작해서 무엇 때문에
무엇으로 넘어가고, 그 순간 화면에 실제로 어떤 그림이 뜨는가.

행을 새로 그리기 전에 이 문서를 읽는다. 그림의 좋고 나쁨은 그림만 봐서는 판단할 수 없고,
**그 그림이 몇 초 동안 떠 있느냐**에 달려 있기 때문이다. 0.35초 스치는 자리와 40초 도는
자리는 같은 기준으로 그리면 안 된다.

기준은 내장 보리다 — 표준 시트 8열 × 9행에 확장 시트 8열 × 4행이 얹힌다
(`docs/art/mochi-sheet.md`). 설치된 `~/.codex/pets/mochi-v3`는 그 전 그림이고 확장이 3행이라 완료
축하만 다르다.

이 문서는 **지금 그렇게 동작한다**는 기록이다. 그 어휘를 왜 그렇게 쌓았는지는
`docs/state-contract.md`에 있다.

## 1. 상태와 그림 사이에는 번역이 세 번 있다

```text
훅 이벤트  ──▶  BehaviorState (20종)  ──▶  PetCapability (17종)  ──▶  Petdex 행 (9종)
언제           무엇을 하는 중인가        무엇을 보여줄 것인가      그림

ReactionPolicy  BehaviorController    PetCapabilityMapping    AnimationResolver
                                      (exhaustive switch)     (petdexState + borrows)
```

마지막 번역이 이 프로젝트에서 사람이 가장 자주 헷갈리는 지점이다. 상태는 20개인데 펫이
가진 행은 9개라서 **여러 상태가 같은 행 하나로 모인다.** 상태기가 정상으로 돌아도 화면이
안 바뀌는 일이 여기서 생긴다.

어휘를 어떻게 쌓았는지는 `docs/state-contract.md`에 있다. 요약하면 capability 9종은
Petdex 행을 그대로 뜻하고, 나머지 8종은 Petdex에 개념이 없는 확장이다.

## 2. 표준 9행만 있을 때 보여주는 것

| 상태 | capability | 실제 재생되는 행 | 그 그림 | 출처 |
|---|---|---|---|---|
| `idle` | `idle` | row 0 `idle` | 앉아서 눈 깜박 (6프레임) | authored |
| `wander` `evadePointer` `findSleepSpot` `travelToInterest` | `moveRight` / `moveLeft` | row 1 / row 2 | 걷기 8프레임 (왼쪽은 mirror) | authored |
| `observe` | `observe` | row 8 `review` | 고개 좌우 도리도리 | authored |
| `work` | `work` | row 7 `running` | 앞발로 한 점을 꾹꾹 누르는 작업 모션 | authored |
| `waitingForUser` | `paw` | row 6 `waiting` | 앉아서 위 올려다보며 고개 갸웃 | authored |
| `spark` | `spark` | row 4 `jumping` | 제자리 점프 (5프레임) | authored |
| `celebrate` | `celebrate` | row 3 `waving` | 앞발 들어 인사 (4프레임) | authored |
| `sad` | `fail` | row 5 `failed` | 축 처지는 8프레임 | authored |
| `greet` | `greet` | row 3 `waving` (`celebrate`에서 빌림) | 만나고 헤어질 때의 손 흔들기 | 대체 |
| `thrown` | `thrown` / `thrownLeft` | row 6 `waiting` (`dragged`에서 빌림) | ↑ 끌릴 때와 **같은 그림** | 대체 |
| `dizzy` | `dizzy` | row 5 `failed` (`fail`에서 빌림) | ↑ `sad`와 **같은 그림** | 대체 |
| `nod` | `nod` | row 0 `idle` (`idle`에서 빌림) | ↑ idle과 **같은 그림** | 대체 |
| `lookAtPointer` | `gaze` | row 0 `idle` | ↑ idle과 **같은 그림** | substituted |
| `sit` `sleep` | `sit` `sleep` | row 0 `idle` | ↑ idle과 **같은 그림** | substituted |
| `caught` `dragged` | `caught` `dragged` | row 6 `waiting` | ↑ `paw`와 **같은 그림** | substituted |
| `wake` `stretch` | `stretch` | row 0 `idle` | ↑ idle과 **같은 그림** | substituted |
| `dropped` | `landing` | row 4 `jumping` | ↑ `spark`와 **같은 그림** | substituted |

authored 9 · 나머지는 전부 대체 · placeholder 0. **아홉 행이 전부 쓰인다** — `waving`이 완료
축하를 맡으면서 마지막 빈자리가 채워졌다.

### 확장 시트가 바꾸는 것

위 표는 **Petdex 9행만 있는 패키지**의 결과다. `roamling.json`이 있으면 그 위에 얹힌다.
내장 보리는 아래를 확장 시트에서 직접 그린다.

| 상태 | capability | 확장 후 재생되는 행 | 그 그림 |
|---|---|---|---|
| `lookAtPointer` | `gaze` | row 8 `review` 프레임을 **커서 거리에 따라 1.0~2.0배속** | 꼬리 흔들기 — 가까울수록 빨라진다 |
| `sleep` | `sleep` | 확장 `sleeping` 3프레임 | 바닥에 웅크려 숨쉬기 |
| `caught` | `caught` | 확장 `caught` 4프레임 | 목덜미 잡혀 뒷다리 접힌 자세 |
| `sit` | `sit` | 확장 `sitting` 4프레임 | 앉은 채 눈 감기다 꾸벅 |
| `wake` `stretch` | `stretch` | 확장 `stretching` 14프레임 | 웅크린 채 졸린 눈을 뜨고, 기지개 켜고, 일어나 앉아 눈을 한 번 깜빡이기 |
| `celebrate` | `celebrate` | 확장 `celebrate` 8프레임 | 두 발을 들고 두 번 흔드는 만세 |
| `greet` | `greet` | 확장 `greeting` 4프레임 | 한 발을 들고 좌우로 흔들기 |
| `thrown` | `thrown` / `thrownLeft` | 확장 `thrown` 8프레임, **나는 속도에 따라 0.3~1.5배속** | 눈을 질끈 감고 데굴데굴. 왼쪽은 거꾸로 돈다 |
| `dizzy` | `dizzy` | 확장 `dizzy` 8프레임 | 털썩 떨어져 눈이 빙글빙글 |
| `nod` | `nod` | 확장 `nodding` 8프레임 | 앉은 채 눈 감고 웃으며 쿵-짝 강약 리듬 타기 |

**만세는 일이 끝났을 때만, 손 흔들기는 만나고 헤어질 때만 (사용자 결정 2026-12-22).** 완료(`achievement`)는 `celebrate`, 3분 넘게 친
세션의 작별(5b절)과 폰의 아침 인사(3.3)는 `greet`다. 전에는 셋 다 `smallCelebrate`라 작별에도 만세를 했다. 한 발 그림이 없는
펫 — 쌀과 외부 패키지 — 은 `greet`가 `celebrate`의 그림을 빌려 전과 똑같이 보인다(`animation.rs` `borrows`).

**만세와 손 흔들기의 길이는 그림이 정한다 (사용자 결정 2026-12-22).** 완료 축하를 자기 트랙으로 그린 펫은 그 트랙이
끝날 때까지 상태가 기다리고(최대 1.2초), Petdex의 `waving` 행으로 답하는 펫은 — 쌀과 외부 패키지 —
0.70초 그대로다. 0.7초로 그려진 남의 인사를 더 쥐면 되풀이되기 때문이다(`docs/state-contract.md` 5절).
셸이 펫을 바꿀 때마다 트랙 이름과 길이를 넘기고 규칙은 코어에 있다(`PetRuntime::set_celebrate_track` · `set_greet_track`).
60~150 ms 칸이 빠지지 않게 두 상태의 tick은 1/30초다(`preferred_tick_interval`).

잠·잡힘·앉기·기지개·응시의 다섯이 들어오면서 row 6이 감당하는 상태는 다섯(승인 대기·앉기·잠·잡힘·끌림)에서
둘(승인 대기·끌림)로 줄었다. **남은 대체는 `dragged`와 `landing` 둘뿐이고 둘 다 의도된
대여다.** `landing`은 진짜로 hop이라 점프 행이 맞는 그림이고(팩토리가 그 프레임을
역순·논루프로 다시 타이밍한다), `dragged`는 `caught`와 물리적으로 같은 상황이다 —
`BehaviorController`에서 둘의 차이는 잡힌 펫이 움직이느냐뿐이라 같은 그림이 맞다.
**더 그릴 행은 없다.**

`stretching`은 **두 행을 잇는 유일한 행**이다. `sleeping`의 웅크림에서 출발해 `idle`의
앉은 자세로 끝나야 하므로 양 끝이 이웃 행과 맞아야 한다. `wake` 0.7초와 `stretch` 1.9초가
같은 capability이고 player는 capability가 바뀔 때만 트랙을 되감으므로, 열네 칸이 두 상태에
걸쳐 한 번에 재생된다. 칸마다 길이가 다르다 — 가장 늘어난 f6·f7에서 0.68초 머문다
(`roamling-pet/src/lib.rs` `stretching_frames`, `docs/placement.md` 3.6.3). **두 상태의 합과 트랙의
합(2.6초)은 같아야 하고 테스트가 그것을 본다** (`stretching_track_matches_the_runtime_wake_and_stretch`).

Petdex 9행만 있는 패키지에서 `sit`은 `waiting`이 아니라 **`idle`을 빌린다.** `waiting`의
계약상 뜻이 "사용자에게 막힘 — 승인이나 입력 대기"라, 졸린 펫이 승인을 조르는 신호를
띄우기 때문이다. `waiting`이 마침 앉은 자세인 것은 근거가 못 된다 — Petdex는 행의 뜻만
고정하고 포즈는 펫을 그리는 사람에게 맡긴다.


## 3. 흐름 A — 아무 일도 없을 때

```text
idle (row 0, 앉아서 깜박)
 │
 ├─ 28~58초 뒤 ─────────────────▶ wander (row 1/2, 걷기)
 │   (wanderPause 40 × 0.7~1.45)      │   속도 = walkingSpeed × 몸 너비/96 (3.2)
 │   폰은 10.5~21.8초 (3.2)           │
 │                                    └─ 목적지 도착 ──▶ idle
 │
 └─ 사용자 입력이 75초 없음 ────▶ sit (확장 sitting, 꾸벅)
     + 커서가 170px 밖                │
     + 자리에서 입을 반응이 안 남음     │
     + 이동 중 아님                   └─ 2.4초 뒤 ──▶ director의 답을 따른다 (3.1)
                                                        │
                                       SleepInPlace ────┤  제자리
                                                        │
                                       RestAt(점) ──────┤  findSleepSpot, row 1/2, 0.75배속 걷기
                                                        │  도착하면 director가 그 자리를 다시 잰다
                                       NoRestSpot ──▶ 깨어 있음, 30초 뒤 재시도
                                                        ▼
                                                      sleep (확장 sleeping, 웅크림)
                                                        │
                       입력 0.8초 안에 발생 or 커서 접근 ─┘
                                                        ▼
                                                 wake (확장 stretching 시작)
                                                   └ 0.7초 ─▶ stretch (확장 stretching, 기지개)
                                                                └ 1.9초 ─▶ idle
```

**일어나는 2.6초 동안 펫을 가져갈 수 있는 것은 잡기뿐이다** (R21, `docs/placement.md` 3.6).
커서·자리 이동·agent 반응은 버려지지 않고 `idle`이 된 뒤에 일어난다 — `finish_tick`의 else-if 사슬에서
휴식 바로 다음에 있는 "일어나는 중" 분기가 그 tick을 갖고(`PetRuntime::is_waking`), `ActivityDirector`는
일어나는 펫을 자는 펫과 같게 본다(`PetRuntime::cannot_react`). 승인 대기로 깬 펫은 기지개를 다 켠
다음에 기다리는 포즈가 된다.

### 3.1 취침 자리 판정

**어디서 잘지는 휴식 층이 아니라 `PlacementDirector`가 정한다** (R20, 2026-09-19). 휴식 층
(`pet_runtime/rest.rs`)은 언제 앉고 언제 깨는지만 알고 좌표를 고르지 않는다. `sit`이 끝나는 tick에
`make_situation`이 휴식 단계(`RestPhase::Seeking`)를 실어 보내고, director의 답을 `follow_rest_answer`가
그대로 따른다. 둘로 나뉘어 있던 때의 결함은 `docs/requests.md` B6.

**agent를 지켜보는 중** — 자리가 곧 잠자리다. 다른 곳을 찾지 않는다 (`PlacementDirector::verdict` Priority 7).

| 자리 | director의 답 | 펫 |
|---|---|---|
| 유지 가능 · 몸체가 내용과 안 겹침 · 공유 경계 여유 밖 | `SleepInPlace` | 그 자리에서 잔다. 더 빈 곳이 멀리 있어도 가지 않는다 |
| 유지 가능하지만 몸체 밑에 내용 | 더 나은 좌석이 있으면 `Travel(coveringWork)`, 없으면 `Hold` | 옮겨 앉아 거기서 자거나, 깨어서 자리를 지킨다 |
| 자는 중에 답이 `Hold`로 바뀜 | — | 기지개를 켜고 깬다, 30초 뒤 재시도 |

**agent가 없을 때** — `PlacementDirector::rest_verdict` → `choose_rest_spot`.

| 지금 자리 | director의 답 | 펫 |
|---|---|---|
| 관측된 빈 자리이고, 경계 밖이며, 여유가 24pt 이상 개선되는 후보 없음 | `SleepInPlace` | 제자리 |
| 내용과 겹치거나 여유가 더 큰 후보 있음 | `RestAt(점)` — 모서리와 7×5 격자 중 가는 길이 커서를 지나지 않는 것에서 주변 여유가 가장 큰 빈 곳 (`BasicSafeZonePlanner::clear_destination`) | `findSleepSpot`으로 걸어간다. 걷는 동안 다시 고르지 않는다 |
| 관측한 후보가 전부 내용과 겹치거나 커서 너머 | `NoRestSpot` | 깨어 있고 30초 뒤 휴식 재시도 (`defer_rest`) |
| 필드 없음 | 기존 모서리 배치로 `RestAt` — 커서를 지나는 모서리는 빼고, 남은 것이 없으면 `NoRestSpot` | 걸어가서 잔다 |
| 배회가 꺼져 있음 | 선 자리가 비었으면 `SleepInPlace`, 아니면 `NoRestSpot` | 자동 이동하지 않는다 |

**잠자리로 가는 길은 커서를 지나지 않는다** (B10, 2026-10-02). 쉬는 펫은 커서가 인식 거리(기본 170px) 안이면
깬다 — 회피를 꺼도. 그 거리 안을 지나는 잠자리를 고르면 펫은 가다가 깨고, 커서 바로 바깥에 다시 앉아 같은
잠자리로 또 걸어갔다. 그래서 펫에서 후보까지의 직선이 그 거리 안으로 들어가는 후보는 여유를 재기 전에
뺀다(`PlacementDirector::choose_rest_spot`의 `reachable`). 산책·작업 좌석이 지키던 규칙이고, 근거는
`docs/placement.md` 3.7.

도착하면 그 tick에 director가 선 자리를 다시 잰다(`PlacementDirector::rest_arrival`) — 출발 뒤에 화면이
바뀌었으면 잠들지 않는다. `sleep`에는 종료 타이머가 없으므로 자는 동안에도 매 tick 같은 질문을 하고,
새 캡처에서 내용이 펫 아래에 나타나면 `NoRestSpot`이 돌아와 깬다 — 다른 이유로 깰 때와 똑같이 기지개를 켠다. 이 판정은 같은 위치·크기에서
캡처가 바뀔 때까지 재사용한다(`rest_check`, `PetRuntime::set_luminance`가 다른 필드를 받을 때 비운다) —
Windows는 새 캡처 때만 필드를 넘기지만 macOS는 매 tick 넘긴다.

여유 판정은 배회·작업 좌석과 같은 `ClearanceMap`을 쓴다. 모서리와 현재 화면의 7×5 격자를
후보로 삼고, 내용과 겹치는 곳을 제외한 뒤 몸체에서 내용까지의 거리를 비교한다. 관측된 빈 후보가
있으면 캡처 밖 후보가 우선할 수 없다. 후보 전체를 관측할 수 없을 때만 기존 배치 선호로 돌아간다.
캡처가 없거나 캡처 밖이라는 사실은 내용이 없다는 검증을 뜻하지 않는다.

진단 로그에서는 `place`가 director의 답(`sleep in place` · `rest at x,y` · `no rest spot`)을,
`rest`의 `no clear sleep spot, staying awake`가 휴식 보류를 보여 준다.

**확장 시트가 들어오기 전에는** 이 네 상태가 전부 이미 보고 있던 두 그림(row 6, row 0)
으로 처리됐다. 75초를 기다려 재운 결과가 "앉은 자세 그대로"라서 펫이 잤는지 아닌지
알 수가 없었다. 지금은 넷이 각자 그림을 갖는다 — 꾸벅이는 `sitting`, 웅크린 `sleeping`,
그 둘을 잇는 `stretching`.

### 3.2 걷는 속도와 폰의 산책 (R31, 2026-11-29)

**걷는 속도는 몸 크기를 따른다.** 산책·잠자리로 가기·관심 자리로 가기는 `walkingSpeed × 몸 너비/96`으로
움직인다(`PetRuntime::walking_speed`, 최저 0.4배 `WALKING_SCALE_FLOOR`). 걷기 그림의 재생 속도는 그대로다
(`RuntimeTuning::locomotion_animation_rate`) — 그림 한 바퀴가 그린 몸에 비례한 거리를 가므로, 작게 줄인 펫도
1배와 같은 걸음으로 보인다. 1배(96)에서는 튜닝 값 그대로라 PC·맥의 기본 크기와 녹화 기준은 달라지지 않는다.
커서 피하기는 크기와 상관없이 그대로다(`pet_runtime/evade.rs`).

**폰은 성향이 따로다(R31 · R39).** Android 셸이 `handheld_tuning()`(걷기 사이 멈춤 25 → 17.5~36.25초, `RuntimeTuning::handheld`)으로
펫을 만들고 `PetLoop::set_handheld(true)`를 부르면, 화면을 읽거나 권한을 쓰지 않고 코어만으로 **가장자리 중심 산책**을 한다
(`pet_runtime/roaming.rs` `random_edge_point`):
- 모든 산책 도착점은 안전 영역(`safe`)의 **상·하·좌·우 네 변 위**에만 놓인다. 화면 중앙에 앉거나 잠들지 않는다.
- 지금 가운데에 있으면(가장자리에서 16dp 넘게 떨어져 있으면) 먼저 가장 가까운 변으로 걸어간다.
- 이미 가장자리에 있으면 같은 변을 따라 걷기 55% · 가까운 모서리를 돌아 인접 변으로 가기 25% · 가끔 반대편 가장자리로 건너가기 20%
  (좌↔우는 반대쪽 변으로, 상/하는 좌·우 측변의 가까운 절반으로 이동해 세로 폰 정중앙 종단을 피한다).
- 사용자가 끌어서 내려놓으면(던지기·톡 치기 제외) `HANDHELD_DROP_STAY`(120초, `pet_runtime/holding.rs`) 동안 그 자리에 머문 뒤
  다음 산책부터 다시 가장자리로 이동한다.
- 화면이 둘이면 데스크톱 규칙으로 돌아간다. 데스크톱 셸은 `set_handheld(true)`를 부르지 않으므로 PC·맥 동작과 녹화 기준은 그대로다.

### 3.3 폰의 아침 인사 (R32, 2026-12-21)

**밤새 잠겨 있던 폰을 아침에 처음 풀면, 친구는 웅크려 자는 모습으로 나타나 기지개를 켜고 손을 한 번 흔든다.** 데스크톱
셸은 이것을 부르지 않는다.

```text
잠금 해제 ──▶ sleep (확장 sleeping) ── 1.0초 (+ 친구 순서 × 0.4초) ──▶ wake 0.7초 ─▶ stretch 1.9초 ─▶ greet (한 발 손 흔들기) 1.2초* ─▶ idle
```

- **아침인지는 코어가 정한다** — `moments::morning_greeting_due`: 4시간 넘게 잠겨 있었고(`MORNING_MIN_LOCKED_SECONDS`), 푼 시각이
  현지 4시~12시 전(`MORNING_HOURS`)이고, 오늘 아직 인사하지 않았을 때. 셸은 잠겨 있던 시간과 현지 시각·날짜를 넘기고, 인사한
  날을 저장한다 — 하루 한 번은 앱이나 폰이 다시 켜져도 지켜진다.
- **순서는 이미 있는 것들이다** (`PetRuntime::greet_morning`, `pet_runtime/greeting.rs`). 쉬기의 입력 그대로(`BeginRest` →
  `SeekSleepSpot` → `SleepSpotReached`) 잠에 들이고 — 반응 중인 펫은 먼저 `Calm`으로 세운다 — 때가 되면 휴식이 깨우는 길
  (`cancel_rest_for_activity`)로 깨운다. 기지개가 끝나 `idle`이 된 tick에 `Greet`를 한 번 입힌다
  (`update_morning_greeting`, `begin_tick`에서 상태기 tick 바로 뒤).
- **잠금 해제가 곧 입력인데도 자는 모습이 보이는 이유.** 셸은 다시 나타날 때 입력 시계를 새로 시작하고, 쉬는 펫은 입력 0.8초
  안이면 깬다(3절). 인사 중의 처음 1초만은 그 규칙이 깨우지 않는다(`finish_tick`의 `is_morning_asleep`).
- **끊기.** 깨는 2.6초 동안 펫을 가져갈 수 있는 것은 잡기뿐이라는 규칙은 그대로다. 잡히거나 손을 바라보는 중이면 손 흔들기는
  하지 않는다. 손이 다가와 일찍 깨면 깬 그대로 이어서 흔든다. 일어나기 전에 다시 잠기면(`set_hidden(true)`) 인사는 버리고, 다음
  잠금 해제에 평소처럼 깬다. 손에 들린 펫에게는 시작하지 않는다.
- **흔든 뒤 0.8초는 걷지 않는다** — 깨고 나서 서 있는 시간과 같은 값. 0.8초는 손 흔들기가 끝난 때부터 센다.
- **\* 1.2초는 셸이 트랙을 알려 줬을 때의 길이다.** 알리지 않는 셸에서는 0.7초로 남아 중간에 끊긴다 — Android 셸은 이 코어로 올릴 때
  `set_celebrate_track`과 `set_greet_track`을 부르고, 목록 끝에 붙은 상태·능력 `greet`를 알아야 한다.
- 무작위 수를 뽑지 않으므로 녹화 세션의 재현에는 닿지 않는다. 테스트는 `pet_runtime/greeting_tests.rs`, `moments.rs`.

### 3.4 영상이 화면을 다 차지할 때 — 뛰어나가 숨는다 (R35 · R36, 2026-12-26)

**Windows에서, 화면 인식을 켰을 때만이다.** 보호된 영상(넷플릭스 등)이 펫이 설 곳을 하나도 남기지 않거나, 유튜브 같은 보통 영상이 전체
화면이면 화면 밖으로 나가 있다가, 끝나면 돌아온다. **창으로 보는 영상 위에 서 있으면 배회 중이든 agent 옆이든 가장 가까운 빈자리로 뛰어서
비키고**, 옆에서 하던 일을 계속한다(걷기의 1.4배, `away.rs` `pace`). 무엇을 영상으로 보는지와 까닭은 `docs/protected-video.md`가 정본이고 여기는 흐름만 적는다.

```text
(자고 있으면 wake ─▶ stretch 먼저) ─▶ spark 0.84초 ─▶ wander, 걷기의 1.4배 ─▶ 화면 밖 0.8초
  ─▶ 빼꼼: 0.5초 들어와 2.5초 보고 0.4초에 빠진다 ─▶ 숨음
숨은 동안 agent의 승인 대기만 다시 빼꼼 (답하거나 5분이 지날 때까지)
전체 화면을 끄고 2초, 영상이 그냥 없어지면 15초 ─▶ 빼꼼 0.5초 + 1초 ─▶ wander로 뛰어 들어옴 ─▶ idle
```

- **나가 있는 동안은 `PetRuntime::update_away`(`pet_runtime/away.rs`)가 펫을 갖는다.** `finish_tick`에서 자리 결정·휴식·커서보다
  먼저 불리고, 참을 돌려주면 그 셋은 그 tick에 돌지 않는다.
- **agent 이벤트는 듣되 몸짓으로 옮기지 않는다** — `apply_activity`가 이동과 반응을 버린다. `ActivityDirector`의 상태는 평소대로
  바뀌므로 돌아온 뒤에는 그때 일하는 agent에게 간다. 끝난 일을 늦게 축하하지 않는다.
- **시작하지 않는 때** — 손에 있거나 손이 다가올 때, 일어나는 중, 착지 중, 완료·실패·인사 몸짓 중에는 그것이 끝난 다음에 나간다.
  배회가 꺼져 있거나 펫을 숨겨 두었으면 나가지 않는다.
- **빼꼼의 그림** — 상태는 `idle`이지만 셸은 `TickOutput::peeking_from`을 보고 달리기 줄의 마지막 칸을 멈춰 세운다(왼쪽 가장자리면
  `moveRight`, 오른쪽이면 `moveLeft`). Petdex 표준 줄이라 모든 펫에 있다.
- 테스트는 `pet_runtime/away_tests.rs`, `video.rs`.

### 3.5 음악에 고개 까딱 (R38, 2026-12-28)

**Windows에서 기본으로 켜져 있고, 트레이 메뉴(인식 → 음악에 고개 까딱)에서 끌 수 있다.** 셸은 OS의 미디어 재생 여부(SMTC,
`roamling-win/src/media.rs`)와 화면을 붙잡는지(`keeps_display_on`)만 코어(`PetRuntime::note_media`)에 넘기고, 소리는 듣지 않는다.
규칙과 근거는 [`music.md`](music.md)가 정본이다.

```text
재생 중 + 화면 안 붙잡음 5초 이어짐 ─▶ idle이면 nod 14.8초 (10회, 1.48초/2박) ─▶ idle ─▶ 3~5분 뒤 또 한 번
                                                                      └─ 멈추거나 영상이 앞에 오면 하던 2박 끝내고 idle
```

- **앉아 쉬는 중(`idle`)일 때만 시작한다 (`pet_runtime/music.rs`).** agent·일하는 앱·배회·휴식·응시·잡힘 중에는 시작하지 않으며,
  까딱이는 중에 그중 무엇이든 오거나 글자 위에서 비켜야 하면 즉시 내준다.
- **그림은 내장 보리에만 있다.** 쌀과 외부 패키지는 `nod`가 `idle`을 빌려 가만히 앉아 있는다(`animation.rs` `borrows`).
- 테스트는 `pet_runtime/music_tests.rs`.

## 4. 흐름 B — 커서가 다가올 때

거리 판정은 `PointerInteractionConfiguration` 기본값 기준이다.

```text
                          커서 거리
멈춰 앉은 상태 ────────── 170px 이내 ──▶ lookAtPointer (gaze — 꼬리 흔들기)
                                            ├ 커서가 170px 밖으로 ─▶ idle
                                            └ 7초 넘게 그대로 ─▶ wander (커서 반대쪽, 340px 밖까지)
              ─────────── 100px 이내 ──▶ evadePointer (row 1/2, 걷기 1.4배속)
              ─────────── 50px 이내 ──▶ evadePointer (더 빠르게)
몸체 위 클릭 ───────────── 접근 속도·걷기·작업 상태와 무관
                                            │ mouseDown
                                            ▼
                                        caught (row 6)
                                            │ 4px 이상 끌면
                                            ▼
                                        dragged (row 6, 같은 그림)
                                            │ 버튼 놓음
                                            ▼
                                        dropped (row 4, 점프 그림)
                                            └ 0.84초 ─▶ idle
```

**휙 놓으면 던져진다 (R37, 2026-12-28).** 놓기 직전 0.1초의 손이 1초에 화면 짧은 변 하나보다 빨랐으면 `dropped`가 아니라
`thrown`이다 — 포물선으로 떨어지고, 화면 끝과 바닥에서 튕기고, 멈추면 `dizzy` 2.2초 뒤 `idle`이다. 그동안은 커서도 소식도
끼어들지 못하고, 다시 잡는 것만 된다. 규칙 전부는 [`throwing.md`](throwing.md), 근거는 `pet_runtime/throwing.rs`.

자고 있을 때 커서가 가까이 오면 rest가 즉시 취소되고 `wake`로 간다(흐름 A의 오른쪽 경로).
쳐다보거나 피하는 것은 기지개가 끝난 뒤다 — 그동안에도 잡을 수는 있다.

**세워 둔 커서는 7초쯤 쳐다보고 떠난다** (B11, 2026-10-02). 응시가 7초를 넘기면 배회 쉼을 기다리지 않고
커서에서 멀어지는 길로, 커서에서 340px 밖까지 걸어간다(`PlacementDirector::stroll_verdict`의 `bored`). 배회를
꺼 두면 떠나지 않고, 애정 키를 누른 손은 쓰다듬기라 지루해지지 않는다. 그 전에는 커서가 그대로 있는 한 계속
쳐다봤고, 쳐다보는 펫은 휴식에 들어가지 않으므로 자리를 비운 사이 잠들지도 못했다. 근거는
`docs/placement.md` 3.2.5 · 3.8.

**커서가 시작한 반응은 "포인터 피하기"를 꺼도 끝난다 (2026-12-22, B13).** `EvadePointer`와 `LookAtPointer`에는
타이머가 없고 "커서가 멀다"는 입력으로만 끝난다(`behavior.rs` `handle_pointer`의 `Far`). 그 입력을 보내는 곳이 회피가
켜진 갈래뿐이라, 회피를 끄면 도망치던 펫은 제자리에서 계속 달리고 쳐다보던 펫은 커서가 떠난 뒤에도 꼬리를 흔들었다.
지금은 회피가 꺼진 갈래도 보낸다(`pet_runtime.rs` `finish_tick`) — 도망은 끈 바로 다음 tick에, 응시는 커서가 인식
거리(기본 170px) 밖으로 나가면 끝난다. 회피가 꺼진 펫도 애정 키와 빠른 접근에는 쳐다보므로, 끄는 순간만의 문제가 아니었다.
시험은 `pet_runtime/avoidance_off_tests.rs`.

**직접 클릭 (2026-09-18).** `finish_tick`은 셸이 몸체 위라고 판정하면 클릭 전달을 허용한다.
`pointer_down`은 `touch_down`과 같은 몸체 범위·숨김·상호작용 설정·중복 누름 검사를 거쳐
`begin_catch`로 들어간다. 빠른 접근이나 0.35초 제한은 클릭의 전제 조건이 아니다. 커서를
올리는 것만으로 걷기나 작업을 멈추지는 않는다. 클릭 후 짧은 반응을 재생하는 동안에는 기존처럼
클릭을 통과시키며, 드래그 중에는 몸체 밖에서도 버튼을 놓을 때까지 입력을 소유한다.
기존 빠른 접근 판정(74pt, 380pt/s, 접근 182.4pt/s)과 0.35초 창은 응시가 가능한 상태의
접근 반응·틱 속도에만 남는다(`PointerInteractionModel::evaluate`, `preferred_tick_interval`).

**Android 직접 터치 (A2, 2026-09-17).** 손가락에는 hover/접근 속도가 없으므로 펫 영역 안
`ACTION_DOWN`은 `PetRuntime::touch_down`으로 들어온다. 숨김·상호작용 비활성·이미 잡힌 상태는
거절하고, 데스크톱 `pointer_down`과 같은 `begin_catch`를 호출한다. 이후의 이동 임계값과
잡힘·드롭 타이밍은 `pointer_dragged`·`pointer_up`·`finish_drop` 그대로다. Android 셸은 취소나
소유 손가락 해제도 release로 전달하고 손가락 없는 tick의 포인터를 화면 밖으로 보낸다
(`PreviewRuntime`, `MochiOverlay.SpriteView.onTouchEvent`; 전체 흐름은 `docs/android.md` A2).

**일반 응시는 가만히 앉아 있을 때만 한다 (2026-09-17).** `Idle`·`Sit`·`LookAtPointer`이며
경로가 없고 속도가 1pt/s 이하일 때만 커서를 보고 꼬리를 흔든다. 배회·목적지 이동·휴식 장소
이동 중에는 커서의 `Watching`·`Catchable`이 걸음을 멈추지 않고, 도착해 앉으면 다시 반응한다.
작업·알림·점프 등 별도 반응도 일반 응시로 덮지 않는다. 근거: `PetRuntime::finish_tick`의
`allows_pointer_glance`. 애정 키와 실제 잡기는 아래의 명시적 상호작용으로 유지한다. 작업 자리로
가는 길을 커서가 막고 있으면 부딪치러 가지 않는다 — 다른 자리를 고르거나 선 자리에서 기다린다(`docs/placement.md` 3.2.6).

**앉아 응시하던 중에도 사용자 글자 위에서 벗어나는 걸음은 170px 대역을 무시한다.**
배회 중의 탈출이든 활동 중 자리 감시가 내는 `coveringCaret` · `coveringWork` 걸음이든 같고,
커서가 좌석에 앉아 시작된 `seatUnderPointer` 걸음도 같다 — 커서 때문에 떠나는 걸음이 커서를
보느라 멈추면 자기모순이다.
걷던 중이면 멈추지 않고, 응시 중에 자리가 덮이면 응시를 접고 출발한다. 응시는 경로를
취소하기 때문에, 예외가 없으면 펫이 떠나던 문단 한가운데에 커서가 붙잡아 세워 놓게
된다. 100px 안쪽의 회피와 실제 잡기는 계속 우선한다. 단, 공유 모니터 경계 통과 중에는
안쪽까지 이동한 뒤 회피를 재개하고 실제 잡기만 즉시 받는다.
근거는 `docs/placement.md`의 모니터 경계 규칙과 3.2.2.

**애정 키 (2026-09-10).** 왼쪽 ⌘(macOS) / 왼쪽 Ctrl(Windows)을 누른 채 커서가 170px 안에
오면 위 표의 회피가 전부 꺼진다. 근접 등급이 무엇이든 `lookAtPointer`로 가서 평소처럼
꼬리를 흔들고(`gaze`), **커서가 펫 위에 올라오면** `paw`(row 6 `waiting` — 앉아서 위
올려다보며 고개 갸웃)를 입는다 — 상태는 응시 그대로고 옷만 다르다
(`capability_for`의 `is_petted`). 배치는 커서 소유로 보아 전부 `None`이고, 응시 인내
(`docs/placement.md` 3.2.5)도 세지 않는다 — 쓰다듬는 손은 지겨워지는 대상이 아니다. 잡기는
키나 접근 속도와 무관하게 몸체 클릭으로 받는다. 키를 떼면 그 tick부터 커서
거리에 따라 평소대로 회피한다. 키 상태는 셸이 읽는다 — macOS는
`CGEventSource.keyState`(권한 불필요, `NSEvent.modifierFlags`는 좌우를 구분 못 한다), Windows는
`GetAsyncKeyState(VK_LCONTROL)`.

쓰다듬는 손이 가만히 있거나 **승인·입력 대기(`WaitingForUser`) 중이면 원래 트랙의 0.5배 속도**로
갸웃한다(2026-09-22, R24). 보리의 `waiting` 한 주기는 1.01초이므로 실제로는 **2.02초**다.
쓰다듬는 동안에는 커서 이동 속도에 따라 0.5~2.5배(주기 2.02~약 0.40초) 사이로 가속한다.
20pt/s 이하의 작은 떨림은 무시하고 400pt/s에서 상한에 도달한다. 가속은 0.12초, 감속은 0.30초
시정수로 완화한다. 손이 처음 몸체에 닿는 순간의 접근 속도는 무시하고 기본 속도로 시작한다.
커서가 몸체를 벗어나면 일반 응시의 거리별 속도로 돌아간다. 승인 대기는 포인터 속도에 영향받지 않는다.
근거: `PetRuntime::finish_tick`·`locomotion_rate`의 `HEAD_TILT_BASE_RATE`·`PETTING_*`;
Windows `main.rs`와 macOS
`RoamlingRuntime.swift`는 반환된 `locomotion_rate`를 애니메이션 경과 시간에 곱한다.

**쌀 외부 패키지 응시 (2026-10-02).** 쌀 실사용 v10은 `gaze`만 정면 휴식 → 한쪽 바라보기 →
정면 복귀의 4초 반복으로 정의한다. 거리별 1~2배속에서 실제 주기는 2~4초다. 이전의
좌우 두리번거리기 1.03초(가장 가까울 때 0.515초)를 반복하지 않는다. 승인·쓰다듬기
`waiting`, 에이전트 관찰 `review`, 보리와 공통 속도 규칙은 유지한다.
근거: `output/ssal-polish-v10/build.py`와 패키지 `roamling.json::animations.gaze`;
공통 적용 경로는 `PetRuntime::locomotion_rate` → 셸의 player 경과 시간이다.

**쓰다듬기 하트 (2026-09-22, R25).** 애정 키와 몸체 접촉이 함께 있고 실제 상태가
`LookAtPointer`이면 0.35초 뒤 하트가 시작된다. 가만히 있으면 0.7초, 빠르게 쓰다듬으면
0.2초 간격이며 각 하트는 펫 너비의 0.60배/초 속도로 1.2초 동안 떠올라 사라진다(최대 6개). 손을 떼면 새 하트만 멈추고,
숨김·펫 교체·상호작용 끄기는 즉시 비운다. 승인 대기의 같은 `Paw`에는 하트가 없다.
근거: `PetRuntime::finish_tick`·`set_hidden`·`clear_click_reaction`·`set_interactions_enabled`,
`effects.rs::EffectSystem`. 양쪽 셸은 클릭을 받지 않는 별도 레이어에 공통 도형 좌표를 그린다.
구조·확장 방법·검증 범위는 [이펙트 문서](pet-effects-design.md).

끌지 않고 그냥 클릭하면 `caught → dragged`를 한 바퀴 돌린 뒤 `dropped`로 끝난다. 즉
**클릭도 드래그도 row 6 → row 4 순서로 같은 그림을 본다.**

## 5. 흐름 C — Claude Code / Codex가 일할 때

훅 이벤트는 `CompanionEvent(kind, intensity)`로 정규화되고, `ReactionPolicy`가 거기에
context 배율(작업 중 = 0.8)을 곱해 반응을 고른다. 어휘는 Petdex 정본에 맞춰져 있다.

| hook 이벤트 | kind | 반응 | 상태 | 화면 | Petdex |
|---|---|---|---|---|---|
| sessionStart · userPromptSubmit | `activityStarted` | `spark` | `spark` | row 4 점프 → 0.84초 뒤 idle | `jumping` |
| preToolUse (Read·Grep·Glob) | `inspecting` | `observe` | `observe` | row 8 → 1.03초 뒤 idle | `review` |
| preToolUse (그 외) | `highIntensity` | `work` | `work` | row 7 작업 모션, 유지 | `running` |
| postToolUse | `positive` 0.06 | 없음 | 유지 | 변화 없음 | `idle` |
| postToolUseFailure (Claude) | `setback` | `sad` | `sad` | row 5 → 1.22초 뒤 idle | `failed` |
| permissionRequest · notification | `attentionRequired` | `paw` **항상** | `waitingForUser` | row 6, **다음 훅까지 유지, 최대 5분** | `waiting` |
| stop | `achievement` | `smallCelebrate` | `celebrate` | 확장 만세 → 1.20초 뒤 idle (`waving`으로 답하는 펫은 row 3, 0.70초) | `waving` |
| stopFailure (Claude) | `negative` | `sad` | `sad` | row 5 | — |
| subagentStart (Codex) | `highIntensity` | `work` | `work` | row 7 | `running` |
| sessionEnd | `activityEnded` | 없음 | 5분 침묵 후 `calm` → idle | — | — |

여기에 더해 **에이전트 창 옆으로 걸어가는 이동**이 있다. 활동 위치가 잡히면
`travelToInterest`로 걸어가고(row 1/2), 도착하면 그 이벤트가 요구한 반응을 그 자리에서
입는다.

**걸어가는 중에 도구가 실패하면 그 자리에서 다 시무룩하고 마저 걷는다 (사용자 결정 2026-12-22, B13).** 걷기를 멈추고
`sad` 1.22초를 끝까지 입은 뒤 원래 자리로 간다. 도착하면 하려던 반응은 버린다(`ActivityDirector::dropping_arrival_on_setback`;
포팅 대조군과 비교되는 기본값에서는 꺼져 있고 런타임이 켠다). 멈춘 자리는 대개 창 옆이 아니라 다음 검토가 다시 출발시키는데, 그 출발이 `sad`를 기다린다
(`pet_runtime.rs` `apply_intent`의 `Travel`). 단 캐럿이나 글자를 덮고 섰으면 기다리지 않는다 — 응시와 같은 기준이다
(`PlacementIntent::outranks_glance`). 시험은 `pet_runtime/moment_tests.rs`.

**좌석은 커서에서 인식 거리(기본 170px) 밖에서 고른다.** 기존에는 흐름 B의 응시가 걸음을
멈춰 170px 앞에서 서고 출발하기를 반복했다. 지금은 이동 중 응시를 생략하지만, 커서에
가려진 곳을 목적지로 고르지 않는 배치 규칙은 유지한다. 걷는 중에 커서가 목적지에 앉으면
0.5초 review가 다른 좌석으로 돌리고(`seatUnderPointer`), 다른 좌석이 없으면 선 자리가
깨끗할 때 거기서 멈춰 지켜보고, 캐럿이나 글자 위면 커서 반대쪽으로 187px 비켜선다.
커서가 떠나면 다음 review가 원래 규칙대로 자리로 데려간다. 앉아 있는 펫 옆을 지나는
커서는 대상이 아니다 — 그건 응시다. 사다리 전체는 `docs/placement.md` §3.2.

반응 사이에는 1.5초의 최소 간격이 있다. 단 `attentionRequired`·`negative`·`setback`은
이 간격을 무시하고 즉시 나온다.

### 자리를 지키는 동안 무엇을 입는가

**작업 중 커서 응시 (2026-09-17).** source의 지속 반응이 `work`이거나 현재 상태가
`Work`이면, 일반 마우스의 `Watching`·`Catchable`이 작업을 꼬리 흔들기로 바꾸지 않는다.
잡기 대기 중에도 작업을 유지하고 실제 클릭은 그대로 받는다. 가까운 커서 회피와 애정 키로
명시적으로 쓰다듬는 동작은 유지하며, 그 뒤에도 source가 작업 중이면 작업 모션으로 돌아온다.
창 위치를 못 찾은 source에도 같다. 일반 배회·목적지 이동의 응시 억제는 흐름 B의
앉은 상태 조건으로 별도 적용한다.
근거: `PetRuntime::finish_tick`, `make_situation`, `apply_intent`,
`ActivityDirector::sustained_reaction`.

`holdSeat`은 매 tick마다 현재 반응을 다시 입힌다. **다시 입히는 것은 지속되는 조건뿐이다**
(`work`와 `paw`). 순간인 반응 — 시작 점프, 파일을 읽는 동안의 눈길 — 은 한 번 보여주고
끝나고, 펫은 그냥 그 자리에 있는다.

이걸 구분하지 않아서 1.03초짜리 `review`가 세션 내내 도는 루프가 됐었다.


### Petdex 정본

같은 아홉 행이 Codex 쪽에서도 재생된다. 정본은
`petdex-desktop-native/src/hook_runner.zig:235-250`의 `stateForEvent`다.

```text
user-prompt · session-start        → jumping   "Thinking…"
pre + Read·Grep·Glob               → review    "Reading …"
pre + 그 외 tool                    → running
post                               → idle
notification · approval-request    → waiting   "Waiting for you…"
approval-response · subagent-start → running
stop · session-end · assistant     → waving    "Done."
tool-failure                       → failed
```

**`jumping`은 축하가 아니라 시작 신호이고, `waving`이 완료 신호다.** 그리고 `waving` ·
`failed` · `review` · `jumping`은 duration state라 한 번 재생하고 물러나며, `idle` ·
`running` · `waiting` · 걷기는 다음 이벤트까지 유지된다 (`main.zig:1955`).

§5의 표가 이 정본에 맞춰져 있다. 남은 차이는 하나뿐이다 — **`post`에서 Petdex는 `idle`로
되돌리고 Roamling은 아무것도 하지 않는다.** 툴 하나가 끝날 때마다 자세가 튀면 산만하다는
판단이고, 의도된 차이다.

어휘를 어떻게 맞췄는지는 `docs/state-contract.md`에 있다.

### 승인 대기가 이 흐름의 시금석이다

```text
permissionRequest ─▶ waitingForUser (row 6) ─ 다음 훅 이벤트까지 유지, 최대 5분 ─▶ …
```

에이전트는 사용자에게 막혀 있다. 그래서 펫은 계속 물어봐야 하고, Petdex도 `waiting`을
steady로 분류한다. 이전에는 1.2초 만에 `observe`로 넘어가서, 승인 프롬프트를 띄워 놓고
사용자가 실제로 오래 본 그림은 앞발이 아니라 `review`였다.

승인 요청은 확률로 굴리지도 않는다. 세 번에 두 번만 물어보는 펫은 신뢰를 못 얻는다.

**승인이 났다는 훅은 없다.** 승인 뒤에 오는 것은 그 도구가 끝난 뒤의 `PostToolUse`뿐이고, 그것은 평소에는
버려지는 일상 진행이다(`Positive` 0.08 < `ROUTINE_POSITIVE_INTENSITY`). 그대로 두면 갸웃은 다음 도구의
`PreToolUse`까지 — 승인받은 명령이 도는 내내, 그리고 그 뒤로도 — 이어진다. 그래서 **승인 대기를 입고 있는
agent에게서 온 일상 진행은 "물어본 도구가 돌았다 = 답을 받았다"로 읽고 `work`로 돌린다**
(`ActivityDirector::handle_event`, `resuming_after_approval`; 포팅 대조군과 비교되는 기본값에서는 꺼져 있고
런타임이 켠다). 도구가 끝나야 알 수 있으므로 긴 명령이 도는 동안의 갸웃은 남는다 — `docs/requests.md` B8.

## 5b. 흐름 D — 지정한 앱에서 일할 때

에이전트가 아닌 활동 source가 하나 있다. **사용자가 메뉴에서 고른 앱**이다(한글·한쇼·
파워포인트처럼 코딩과 무관한 앱을 쓰는 사람을 위한 것이다). 셸이 0.5초마다 세 가지만
읽고(`RoamlingRuntime.sampleWorkingApplication`) — 앞에 있는 앱의 id, 그 앱이 지정 앱인지,
마지막 키 입력 후 초 — 그것이 무슨 뜻인지는 `rust/roamling-core/src/focus_activity.rs`가
전부 정한다.

**이 source는 §5와 달리 사건을 내지 않는다.** 매 샘플 "지금 이렇다"를 선언하고
(`StateDeclaration`), 반응은 그 선언이 **바뀔 때** 정해진다. 상태형 source의 설계 전체는
`docs/state-sources.md`에 있고, 2026-09-12 이전의 사건형 구조와 그때 붙어 있던 우회 코드의
기록은 `docs/history/focus-activity-flow.md`에 있다.

### 상태 넷과 이정표 둘

`source_state.rs`의 낱말이다. 왼쪽이 source가 말하는 것, 오른쪽이 펫이 입는 것이다.

| 등급 | 뜻 | 도착 반응 | 유지 반응 |
|---|---|---|---|
| `Away` | 이 source는 볼 것이 없다 | — (좌석 반납) | — |
| `Beside` | 앞에 있지만 하는 일은 모름 | `calm` (걸어와 앉기) | 없음 — 그냥 앉아 있음(row 0) |
| `Active` | 일하는 중 | `work` | `work` (row 7) |
| `Paused` | 하다 멈춤 | `paw` | `paw` (row 6, 갸웃) |

| 이정표 | 언제 | 반응 |
|---|---|---|
| `SittingStarted` | 그 세션의 첫 키 입력 | `spark` (점프, row 5) |
| `SittingEnded` | 3분 이상 친 세션이 끝남 | `greet` (한 발 손 흔들기) |

이정표는 **등급이 그대로여도 전이로 친다**(`SourceStates::declare`). 그리고 등급 반응을
이긴다 — 첫 키 입력은 `Active`(= `work`)로 가는 전이지만 점프가 나간다(`reaction_for`).
점프는 **도착 반응이라 한 번만** 나가고, 그 뒤 펫이 계속 입는 것은 **유지 반응** `work`다
(`sustained_reaction`). 순서를 지키는 것이 타이머가 아니라 이 구분이다.

### 사용자가 한 일 → 무엇이 나가는가

| 사용자가 한 일 | 선언 | 화면 |
|---|---|---|
| 지정 앱이 앞으로 옴 | `Beside` | 창 옆으로 걸어와 그냥 앉음. 점프·갸웃 없음 |
| 그 세션의 첫 키 입력 | `Active` + `SittingStarted` | 점프, 이어서 row 7 |
| 세션 안의 다음 키 입력 | `Active` | row 7, 유지 |
| 마지막 키 입력 후 10초 | `Paused` | row 6 (갸웃) |
| 갸웃 중 키 입력 | `Active` | row 7 |
| 갸웃 10초 | `Away` | 자리를 비우고 원래대로 돌아다님 |
| 돌아다니는 중 다시 키 입력 | `Active` | 걸어와서 row 7, 점프 없음 |
| 키 없이 보기만 함 | `Beside`를 0.5초마다 다시 | 옆에 계속 앉아 있음 |
| 다른 앱이 3초 미만 앞에 옴 | 같은 등급, `focused: false` | 앉은 채. 포커스만 놓는다 |
| 다른 앱이 3초 이상 앞에 옴 | `Away` (+ 누적 3분이면 `SittingEnded`) | 있는 자리에서 인사하고 자리 비움 |
| 지정 앱 → 다른 지정 앱 | 한 샘플에 옛 것 `Away` + 새 것 `Beside` | 새 창으로 걸어가 앉음. 그 앱의 첫 키에 점프 |
| 펫 자신이 앞에 옴 (메뉴·설정) | **직전 선언을 이정표만 떼고 다시** | 아무 일 없음. nil은 "모름"이지 "떠남"이 아니다 |
| agent가 자리를 지킴 | 선언은 그대로 계속 | agent 옆에 그대로 — 아래 "agent와 같이" |

**선언이 2초(`STATE_EXPIRY`) 동안 갱신되지 않으면 `Away`로 만료한다**
(`SourceStates::expire`, 매 틱 `pet_runtime`에서 부른다). 셸이 말을 멈춘 것을 감지하는 유일한
장치다. 앞의 앱을 모를 때(nil) 코어가 직전 선언을 다시 내주는 것도 이 만료 때문이다 — 안 그러면
메뉴를 2초 넘게 연 것만으로 세션이 끝난다.

### 왜 앱이 아니라 키 입력에 반응하는가

앱이 앞에 온 것만으로는 사용자가 무엇을 하려는지 알 수 없다. 문서를 읽는 사람 옆에서 10초마다
갸웃하는 펫은 "never annoying"을 정면으로 어긴다 — 첫 구현(v1)이 그랬고, 써 보고 바로 나온
수정이 이것이다. 그래서 앱이 앞에 오면 옆에 앉기만 하고(`Beside`), 점프는 **그 세션의 첫 키
입력**에, 갸웃은 **타이핑이 멈췄을 때**만 나온다. 갸웃도 10초(`WAITING_BEFORE_RELEASE`)면 자리를
돌려주고 원래대로 돌아다닌다 — 질문이지 감시가 아니다.

**세션은 앱 앞에 있는 한 이어진다.** 거르는 단계가 둘이다. **3초**(`FOCUS_GRACE`)가 "떠났는가"를
정하고, **2분**(`BREAK`)이 "돌아온 것이 새 세션인가"를 정한다. 2분 안에 같은 앱으로 돌아오면 같은
세션이라 다음 키 입력은 점프 없이 바로 일하고, 2분 넘게 떠났다 오거나 다른 지정 앱으로 바뀌면 새
세션이라 첫 키 입력의 점프가 다시 걸린다. 유예가 없으면 브라우저를 1초 보고 온 것도 "끝 → 시작"이
되어 펫이 종일 일어섰다 앉는다.

**Cmd-Tab과 Alt-Tab도 키 입력이다.** 그래서 그 앱이 **끊김 없이 앞에 있기 시작한 첫 샘플보다
나중에** 눌린 키만 타이핑으로 센다(`now - seconds_since_key > in_front_since`). 다른 앱이나 nil이
한 샘플이라도 끼면 다시 센다. **갸웃까지의 10초도 셀 수 있는 마지막 키부터 잰다**
(`last_counted_key_at`, `keys_stopped`). 원시 `seconds_since_key`로 재면 타이핑 중 Cmd-Tab으로 다른
창을 보고 돌아오는 키 두 번이 10초 창을 다시 시작시켰다.

### 손 흔들기 — 3분 이상 친 세션이 끝날 때

떠남(3초 유예 뒤)에 이번 세션의 타이핑 누적이 3분(`WAVE_AFTER_TYPING`) 이상이면 `Away` 선언에
`SittingEnded`를 싣는다(`end_milestone`). **phase와 무관하다** — 앉아 있든, 갸웃 중이든, 갸웃
5초 뒤 자리를 돌려주고 돌아다니는 중이든. 보통은 타이핑을 멈추고 한참 뒤에 앱을 닫기 때문에,
"펫이 그 앱 옆에 있을 때만"으로 두면 손 흔들기가 거의 안 나온다. director는 좌석을 비우기
전에 **펫이 있는 자리에서** 그 반응을 입힌다(`apply_state_transitions`) — 걸어오지 않는다.
누적은 떠나는 순간 0이 된다: 흔들었든 아래 규칙으로 안 흔들었든, 곧 다시 떠나도 또 흔들지 않는다.

누적은 **`Active`인 동안에만** 쌓인다(`typed_seconds += elapsed`). 읽기만 한 시간은 안 센다.

### 쉬는 펫

director가 **전이를 보관한다**(`state_transitions`). 쉬는 펫에게는 아무것도 입히지 않고, 깨는
첫 순간에 그때 유효한 것을 입힌다. source는 펫이 쉬는지 알 필요가 없다 — 그냥 계속 선언한다.
예외는 손 흔들기 하나다: `SittingEnded`가 대기 중이면 director가 `CancelRest`를 내서 펫을
먼저 깨운다. 3분 일한 끝의 인사는 늦게라도 보여야 하기 때문이다.

### agent와 같이 있을 때 — agent가 우선이다 (2026-09-11 사용자 확정)

Claude Code에 메시지를 보내고 편집기에서 타이핑했더니 20초 동안 반응이 없다가 점프 없이
`running`이 됐다. attention 점수로 방금 시작된 agent 턴 ≈ 62와 첫 키 입력의 점프 ≈ 61이 이력
여유(12) 안이라 점프가 밀렸고, 거꾸로 갸웃(긴급 · 100)은 일하는 agent의 자리를 곧바로 뺏었다.
타이핑은 지고 멈추면 이기는 상태였다.

**규칙: agent가 자리를 지키는 동안 지정 앱의 상태 전이는 펫에게 가지 않는다**
(`apply_state_transitions`의 첫 분기, 술어는 `agent_on_duty`). "지키는 동안"은 30초(attention이
이벤트를 세는 시간) 안에 들은 agent 이벤트가 있거나, 자리 주인이 agent이고 5분 침묵 만료 전인
것이다 — 뒤의 절반이 도구 하나가 긴 agent의 자리를 지킨다. attention(점수 · 이력 여유 · dwell ·
쿨다운)은 그대로다.

막혀 있는 동안 source가 다시 말할 필요는 없다. **선언은 어차피 0.5초마다 갱신되므로**, agent가
자리를 놓는 순간 다음 샘플에 지정 앱이 이긴다. 그동안 보관된 전이는 둘로 갈린다:

- **인사(`SittingStarted`)는 보관한다.** 등급이 `Paused`로 넘어가도 이정표를 새 전이에 옮겨
  단다(`declare_state`). 자리를 받은 그때 점프한다 — 못 본 점프는 쓴 것이 아니다.
- **작별(`SittingEnded`)은 버린다.** agent 옆에서 끝난 세션은 펫의 것이 아니었다. 남겨 두면
  agent가 몇 초 뒤 끝났을 때 그 축하 직후에 늦게 튀어나온다(실제로 그랬다).
- `Away` 전이는 인사를 **덮는다** — 세션이 끝난 뒤의 늦은 인사는 없다.

**끝을 알리는 반응은 끝까지 보인 뒤에 앱이 자리를 받는다 (2026-12-22, B13).** 펫이 `celebrate` · `sad` · `greet`를
입고 있는 동안 지정 앱의 전이는 보관된다(`pet_runtime.rs` `desk_access` → `DeskAccess::Telling`,
`apply_state_transitions`). 이 셋은 한 번 지나가면 아무도 다시 보내지 않는다. 그전에는 agent가 끝나는 바로 그 tick에
앱이 자리를 받으며 덮어서, 지정 앱이 앞에 있으면 완료 만세가 한 프레임도 안 보였다.

- 기다림은 시계가 아니라 **상태가 끝나는 것**으로 끝난다. 반응이 끝난 tick에 앱이 자리를 받고, 밀린 인사 점프도 그때 한다.
- **다음 agent 턴은 기다리지 않는다.** 새 턴은 지난 턴의 만세보다 새 소식이다.
- 지정 앱에서 다른 지정 앱으로 바로 넘어갈 때도 같다. 앞 앱의 손 흔들기가 끝난 뒤 새 앱 옆으로 간다.
- 만세 도중에 앱을 떠난 세션의 작별은 버린다 — 위의 "작별은 버린다"와 같은 이유다.

### 그 밖에

**키 입력 판정에 훅을 쓰지 않는다.** macOS는 `CGEventSource.secondsSinceLastEventType(_:
eventType: .keyDown)`으로 "얼마나 지났는지"만 묻는다. 무엇을 눌렀는지는 아무도 볼 수 없고
권한도 필요 없다. Windows 쪽 대응은 `docs/windows.md` W8에 있다.

**`CompanionEventKind::present`는 이 source가 사건형이던 때 늘어난 kind인데, 이제 아무도 만들지
않는다.** 지우지 않은 이유는 `activity.rs`의 주석에 있다 — kind가 FFI를 인덱스로 건너서
differential 픽스처 10개가 위치로 이름을 부른다.

기본값은 **채워져 있다** — Windows는 한컴 셋(`Hwp.exe` · `HShow.exe` · `HCell.exe`)과 MS Office
셋(`WINWORD.EXE` · `POWERPNT.EXE` · `EXCEL.EXE`), macOS는 MS Office 셋뿐이다(맥에서는 한글·한쇼를
쓰지 않는다). 처음 실행부터 이 흐름이 돈다. **켜져 있는 것만으로 성가셔지지 않는 이유는 위에
있다** — 앱이 앞에 와도 옆에 앉기만 하고, 점프는 첫 키 입력에, 갸웃은 타이핑이 멈춰야 나온다.
메뉴에서 전부 끈 빈 목록은 명시적으로 저장되어 다음 실행에 기본값이 되살아나지 않는다.

## 6. 전이 시간표

| 상태 | 얼마나 머무는가 | 무엇이 끝내는가 | 정의 위치 |
|---|---|---|---|
| `idle` | 28~58초 (`wanderPause` 기본 40초, 2026-09-04부터). 폰은 10.5~21.8초(15초, 3.2) | 배회 스케줄러 | `RuntimeTuning.wanderDelay` · `RuntimeTuning::handheld` |
| `wander` | 목적지까지 (160pt/s × 몸 너비/96, 최저 0.4배 — 1배는 160) | 도착 | `MovementController` · `PetRuntime::walking_speed` |
| `sit` | 2.4초 | 고정 타이머 | `RestConfiguration.sittingDuration` |
| `findSleepSpot` | 목적지까지 (걷는 속도의 0.75배, 1배는 120pt/s) — director가 `SleepInPlace`를 주면 아예 건너뜀 (3.1) | 도착 | `rest.rs` `follow_rest_answer` |
| `sleep` | 무제한 | 입력 0.8초 · 커서 접근 · director의 `NoRestSpot` | `rest.rs` `update_rest_lifecycle` |
| `wake` | 0.7초 | 고정 — 잡기만 끊는다 | `behavior.rs` `timing::WAKE` |
| `stretch` | **1.9초** | 고정 — 잡기만 끊는다. 포팅 대조군은 1.0초(`timing::STRETCH`)로 비교되고 런타임이 `timing::FULL_STRETCH`를 넣는다 | `BehaviorController::with_stretch_duration` |
| `dropped` | **0.84초** | 고정 — 점프 행을 빌리므로 Petdex `jumping` 표준 | `BehaviorTiming.dropped` |
| `spark` | **0.84초** | 고정 — Petdex `jumping` 표준 | `BehaviorTiming.spark` |
| `observe` | **1.03초** | 고정 — Petdex `review` 표준 | `BehaviorTiming.observe` |
| `celebrate` | **0.70초**, 자기 만세를 그린 펫은 그 길이(최대 **1.2초** — 내장 보리) | 고정 — 0.70초는 Petdex `waving` 표준이고 포팅 대조군도 그 값이다 | `timing::CELEBRATE` · `timing::FULL_CELEBRATE` · `PetRuntime::set_celebrate_track` |
| `greet` | 위와 같다 — 자기 손 흔들기를 그린 펫은 그 길이(내장 보리 **1.2초**), 아니면 **0.70초** | 고정 | `PetRuntime::set_greet_track` |
| `sad` | **1.22초** | 고정 — Petdex `failed` 표준 | `BehaviorTiming.sad` |
| `waitingForUser` | **최대 5분** | 다음 훅 이벤트. 거부하거나 Esc로 끊으면 훅이 오지 않으므로 5분 동안 소식이 없으면 놓는다(사용자 결정 2026-12-23). 지정 앱은 source가 5초 뒤 자리를 비운다 | 상태 타이머는 없음 — `activity.rs` `SILENCE_BEFORE_EXPIRY`, `ActivityDirector::expire_silent` |
| `work` | **최대 5분** | 다음 이벤트·커서·배회·휴식. 5분 동안 소식이 없으면 놓는다 | 상태 타이머는 없음 — 위와 같은 `expire_silent` |
| `lookAtPointer` | 커서가 170px 안에 있는 동안 — 배회가 켜져 있으면 7초 남짓까지 | 커서 이탈, 또는 7초 넘긴 응시 뒤 떠남 | `handlePointer` · `PlacementDirector::stroll_verdict` |
| `caught` / `dragged` | 마우스를 놓을 때까지 | mouseUp | `petOverlayMouseUp` |
| `thrown` | 대개 **2~4초**, 최대 6초 | 바닥에서 멈춤 · 다시 잡기 | `pet_runtime/throwing.rs` `end_flight` |
| `dizzy` | **2.2초** | 고정 — 잡기만 끊는다 | `timing::DIZZY` |
| 화면 밖에 숨음 (3.4) | 영상이 도는 동안. 멈춘 영상은 **10분** | 전체 화면을 끄고 **2초** · 영상이 그냥 없어지고 **15초** · agent의 승인 대기(빼꼼만) · 잡기 | `pet_runtime/away.rs` · `video.rs` `FORGET_AFTER` |
| 휴식 진입 조건 | 사용자 입력 **75초** 무발생 | — | `RestConfiguration.idleBeforeRest` |
| 지정 앱 타이핑 유지 | 마지막 키 입력 후 **10초** | 키가 멈춤 → 갸웃 | `focus_activity.rs` `TYPING_WINDOW` |
| 지정 앱 갸웃 | **10초** (사용자 결정 2026-09-12) | 키 입력 → 타이핑, 아니면 자리 해제 | `focus_activity.rs` `WAITING_BEFORE_RELEASE` |
| 지정 앱 이탈 유예 | **3초** | 다른 앱이 계속 앞에 있음 | `focus_activity.rs` `FOCUS_GRACE` |
| 새 세션 기준 | **120초** 이상 떠나 있었거나 다른 지정 앱 | — | `focus_activity.rs` `BREAK` |
| 손 흔들기 기준 | 이번 세션 `Active` 누적 **180초**, 떠날 때 등급 무관(자리를 비운 뒤도) | 180초 이상이면 떠나는 순간 누적 0(agent가 자리를 지켜 버려졌어도). 그 미만은 짧은 휴식을 넘어 이어짐 | `focus_activity.rs` `WAVE_AFTER_TYPING` |
| 지정 앱 선언 만료 | **2초** 갱신 없음 → `Away` | 셸이 다시 선언 | `source_state.rs` `STATE_EXPIRY` |
| 지정 앱 샘플 간격 | **0.5초** | — | `RoamlingRuntime.focusSampleInterval` |
| 지정 앱 앞의 앱을 모름(nil) | 모르는 동안. **직전 선언을 이정표만 떼고 다시 낸다** — 만료를 막을 뿐 아무 일도 일어나지 않는다. 시계는 흐름 | 앱이 다시 보임 → 그때 상태에 맞는 선언 | `focus_activity.rs` `observe` |
| 인사 점프 | **0.84초** (도착 반응, 한 번) — Petdex `jumping` 표준. 끝나면 유지 반응 `work`로 | `BehaviorTiming.spark` | `source_state.rs` `reaction_for` |

자기 타이머가 없는 반응은 둘뿐이고, 둘 다 Petdex가 steady로 분류한 것이다 — **작업 중**과
**사용자를 기다리는 중**. 둘은 다음 이벤트가 끝내고, 이벤트가 5분 동안 없으면 놓는다. 나머지는 전부 자기 길이가 있고, **Petdex 어휘를 쓰는 것은 Petdex와 같은
길이다.** 규격대로 그려진 남의 펫을 가져와도 제작자가 의도한 속도로 재생되어야 하기
때문이고, 그건 시계가 맞을 때만 참이다.


## 7. 그래서 어떤 그림을 오래 보는가

에이전트를 켜 놓고 일하는 하루 기준, 화면 점유 시간 순서다.

1. **row 7 `running`** — 검색 외 모든 tool 실행 중. 타이머가 없어 툴이 도는 내내 돈다.
2. **row 0 `idle`** — 기본값. 확장 시트가 없는 패키지에서는 `wake` · `stretch` · 커서 응시가 모두 여기로 떨어진다.
3. **row 1/2 걷기** — 배회, 이동, 도망, 잠자리 찾기(자리가 안 좋을 때만).
4. **row 6 `waiting`** — 승인 대기(최대 5분)와 끌림. 앉기·잠·잡힘은 확장 행으로 나갔다.
5. **row 8 `review`** — 파일을 읽거나 검색할 때 1.03초씩.
6. **확장 `celebrate`** — 턴 완료 1.20초. `waving`으로 답하는 펫은 row 3에서 0.70초.
7. **확장 `greeting`** — 3분 넘게 친 세션의 작별(과 폰의 아침 인사) 1.20초.
8. **row 4 `jumping`** — 턴 시작 0.84초. 착지도 이제 0.84초를 채운다(아래 참조).
9. **row 5 `failed`** — 실패 1.22초.

이전과 비교하면 순위가 뒤집혔다. `review`는 1위에서 5위로 내려갔고(커서 응시가 빠지고
타이머가 생겼다), `waiting`은 1.2초짜리에서 **다음 훅까지(최대 5분) 유지**로 올라갔다.

**오래 도는 그림은 이제 `running` 하나다.** 나머지는 전부 짧게 스친다. 작화 기준도 그렇게
갈린다 — `running`은 "수십 초 반복해도 안 거슬리는가", 나머지는 "1~2초 안에 읽히는가".

### 착지는 아무도 못 봤다 — 고쳐졌다 (발견 2026-09-03, 수정 2026-09-04)

**놓으면 착지 동작 없이 곧장 커서 회피로 들어갔다.** Windows에서 처음 눈에 띄었지만 공유
코어의 동작이라 macOS도 똑같았다. 아래는 진단이고, 수정은 이 절 끝에 있다.

```text
놓음 -> finish_drop -> MouseReleased -> BehaviorState::Dropped
                                        timing::DROPPED = 0.840초 유지되도록 되어 있고
                                        landing 트랙은 0.50초짜리로 authored돼 있다

그런데 매 tick이 BehaviorInput::Pointer(근접도)를 넣는다 (pet_runtime.rs)
handle_pointer는 is_held()일 때만 거부한다 -- Dropped는 held가 아니다
-> 다음 tick에 LookAtPointer / EvadePointer 로 전이
```

**놓은 직후에는 커서가 펫 위에 있을 수밖에 없다** — 방금 거기에 놓았기 때문이다. 그래서
근접도가 `Far`일 수가 없고 `Dropped`는 한 tick도 버티지 못한다. 0.84초짜리 상태와 0.5초짜리
authored 트랙이 **구조적으로 도달 불가능**하다.

이것이 의도가 아니라는 증거는 `MascotPetFactory`의 주석이다 — *"Without this, `landing`
falls through to jumping and the pet throws a full celebration every time it is dropped."*
누군가 "떨어뜨릴 때마다 축하 동작이 나온다"를 보고 landing을 따로 그렸다. 그 수정이 의미가
있으려면 landing이 보여야 한다.

**핵심은 이것이다: 놓은 직후의 커서 근접은 신호가 아니라 그 조작의 부산물이다.** 사용자가
다가간 것이 아니라 거기에 놓은 것뿐이다. `is_held()`가 잡는 중에 포인터를 무시하는 것과 같은
이유가 놓은 직후에도 잠깐 서야 한다.

#### 고치는 자리에 따라 파장이 다르다

| 위치 | 다시 만들어야 하는 것 |
|---|---|
| `behavior.rs`의 `handle_pointer` | `behave` fixture 3,654 케이스까지 |
| **`pet_runtime.rs` — 착지 중에는 Pointer를 먹이지 않는다** | **녹화 트레이스만** |

후자가 훨씬 작다. 런타임에 이미 `caught_animation_until` · `click_reaction_until` 같은
"until" 타이머가 있고 `finish_drop`이 그것들을 비우므로, 같은 모양으로 하나 더 두면 된다.

#### 정한 것

- **드롭만 보호한다.** `Spark` · `Celebrate` · `Sad`도 같은 구조지만 그쪽은 커서가 우연히
  온 것이라 반응하는 편이 맞다. 드롭만 커서 위치가 조작의 부산물이다.
- **`timing::DROPPED`(0.84초) 전체를 보호한다.** 착지하고 한 박자 뒤에 사용자를 알아채는
  편이 자연스럽고, 이미 있는 숫자라 새 상수가 생기지 않는다.

#### 어떻게 고쳤나 (2026-09-04)

`pet_runtime`에 `landing_until`을 두고 그 동안 `BehaviorInput::Pointer`를 넣지 않는다.
길이는 `timing::DROPPED` 그대로라 새 상수가 생기지 않았다. 녹화 세션에서 펫이 25 tick
(0.833초) 자세를 유지하고 그 다음 tick에 커서를 알아챈다.

**녹화가 이 버그를 잡고 있지 않았다는 것도 같이 드러났다.** 드래그 중 가짜 커서가
따라가지 않아 놓는 순간 커서가 347포인트 밖에 있었고, 그것이 착지가 방해받지 않는 유일한
거리였다. 커서를 드래그에 붙인 뒤에야 트레이스에 버그가 나타났다.

#### 왜 맥에서 하는가

공유 코어라 macOS도 같이 바뀌고 `RuntimeTrace.txt`(40초 녹화)가 달라진다. `CLAUDE.md`는
"통과시키려고 다시 만들지 않는다"고 못박아 두었는데, **의도한 동작 변경은 정당하게 다시 만드는
경우**다 — 다만 그 재생성과 실사용 확인이 맥에서만 된다.


## 8. 이 흐름을 보고 알 수 있는 것

- **row 6이 겸하는 상태가 다섯에서 둘로 줄었다.** 남은 것은 승인 대기와 끌림이고, 앉기·
  잠·잡힘은 확장 행이 가져갔다. 이제 집어 올리면 화면이 바뀐다.
- 대체로 도는 상태 중 **그릴 그림이 없는 것은 없다.** `gaze`는 커서 거리로 `review` 행의
  재생 속도를 바꾸는 방식으로, 나머지는 확장 시트로 해결됐다.
- **빈 셀은 표준 15칸 · 확장 3칸이다** (구르기·어지러움·리듬 타기 세 줄은 꽉 찼다). 행 단위로는 꽉 찼지만 셀 단위로는 그렇지 않다.

  ```text
  표준 spritesheet.webp (8×9, 57/72)          확장 (8×8, 61/64)
  0 idle           XXXXXX..                    9  sleeping+caught  XXXXXXX.
  1 running-right  XXXXXXXX                    10 sitting+손 흔들기  XXXXXXXX
  2 running-left   XXXXXXXX                    11 stretching       XXXXXXXX
  3 waving         XXXX....                    12 celebrate        XXXXXXXX
  4 jumping        XXXXX...                    13 stretching 뒤     XXXXXX..
  5 failed         XXXXXXXX                    14 구르기           XXXXXXXX
  6 waiting        XXXXXX..                    15 어지러움         XXXXXXXX
  7 running        XXXXXX..                    16 리듬 타기         XXXXXXXX
  8 review         XXXXXX..
  ```

  확장은 표준 시트의 빈 칸이 아니라 **`roamling.json`이 가리키는 자기 시트**에 둔다.
  그래야 `pet.json`과 `spritesheet.webp`가 9행 계약 그대로 남는다. 인덱스는 패키지 격자
  끝에서 이어지므로 72번이 확장 시트의 첫 칸이다 — 그래서 한 트랙이 두 시트를 섞을 수
  있고, `gaze`가 표준 64~69를 빌리는 것이 그 경우다.
- **지면선이 모든 행에서 175로 맞았다.** `jumping`의 시작·끝 프레임이 25px 가라앉아 턴이
  시작될 때마다 바닥에 잠기던 것이 이때 고쳐졌다. `pet_qa.py`의 면제도 행 단위(`--allow-airborne 4`)
  에서 프레임 단위(`--allow-airborne r4c1`)로 좁혀져서, 지금 면제되는 일곱 프레임은 전부
  실제로 공중에 있다. 게이트는 표준 57칸·확장 31칸 0실패다 — 명령은 `docs/art/mochi-sheet.md`.


## 9. 확인 방법

- **메뉴 → 펫**에 로드된 패키지의 커버리지(authored / 대체 / 대체 불가)가 뜬다.
- **메뉴 → 진단 기록 복사**로 `pet` 카테고리 전이를 보면 상태는 도는데 그림이 안 바뀌는
  상황이 그대로 드러난다. 위 표의 "같은 그림" 항목들이 여기서 확인된다. 복사되는 것은 **최근 30분**이다
  (R28). 그 전부터 이어진 상태는 범주마다 마지막 한 줄씩 맨 위에 남고, 시간은 30분 창의 시작이 0초라 그
  줄들은 음수다. 기록이 30분보다 짧으면 첫 줄이 0초다. 버퍼 자체는 범주별 전이 2,000줄 그대로다
  (`roamling-win/src/diagnostics.rs` · `Sources/RoamlingCore/DiagnosticsLog.swift`).
