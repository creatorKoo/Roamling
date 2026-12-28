# Pets: what Roamling needs, what Petdex gives, and what it borrows

**내장 펫 (2026-10-05): 보리 / Bori, 쌀 / Ssal.** macOS의 `BuiltInPetKind`는 `.mochi`와 `.ssal`이다.
쌀은 Windows와 같은 승인 원본·매니페스트·Rust 팔레트로 구성한다. FatMochi 제품 리소스와 팩토리는
제거했고, 저장된 `fat-mochi` 내장 선택만 쌀로 이전한다. 외부 패키지와 기존 보리 색은 보존한다.
9색·설정·검증 흐름은 [쌀 실시간 팔레트](ssal-palette.md). 아래 FatMochi 커버리지는 제거 전 역사다.

**표시 이름 이력 (2026-09-17): 보리 / Bori.** 기존 `Mochi`의 표시 이름만 바꿨다.
`BuiltInPetKind.displayName`·Rust `PetAsset.display_name`은 `Bori`를 반환하고, 한국어 메뉴는
`pet.name.bori`를 통해 `보리`로 표시한다. 기존 `FatMochi`의 표시 이름은 `FatBori`다.
당시 `mochi`, `fat-mochi`, `mochi-v3`, manifest ID·설정 키·리소스 경로·FFI 이름은 호환성을 위해 유지했다.
외부 설치 패키지는 `displayName`을 그대로 사용하며, 기존 사용자 파일을 수정하지 않는다.
이 문서와 과거 제작 기록에서 쓰는 Mochi는 같은 자산의 이전 이름이다.

검증 (2026-09-17): `scripts/test.ps1` 통과(Windows 메뉴 51개·기존 네트워크 검사 1개 ignored,
release 빌드 포함). 외부 패키지 이름 보존과 내장 메뉴 제목은 기존 메뉴 검사에서 확인한다.
Android ARM64·x86_64 빌드와 `assembleDebug`·`lintDebug` 통과(오류 0, 기존 `DataExtractionRules` 경고 1).
APK 리소스에도 `Meet Bori`·`보리를 만나 보세요`가 들어 있음을 확인했다.
이 Windows 호스트에서는 macOS 컴파일·화면 확인을 하지 못했다. 이후 커밋 `1349475`의
[GitHub Check macOS](https://github.com/creatorKoo/Roamling/actions/runs/35114221148)가 통과했다:
Swift·Rust 테스트, 서명 빌드, DMG·ZIP 검증과 패키지에서 꺼낸 앱의 실행 확인까지 포함한다.
실제 사용자에 의한 macOS 메뉴 육안 확인은 이 CI와 별개다.
이번 이름 수정 후 Android 실화면 검사는 재실행하지 않았다. 로그는 미추적
`output/android-setup/bori-{windows-tests,android-native,android-gradle}.log`에 있다.

`docs/architecture.md`는 모듈 경계를, `docs/art/mochi-animation-handoff.md`는 프레임을
어떻게 그리는지를 다룬다. 이 문서는 그 사이다 — **Roamling이 요구하는 동작 목록과 펫
패키지가 실제로 담고 있는 것 사이의 간격**, 그리고 그 간격을 무엇으로 메우는가.

만든 이유는 하나다. 2026-08-30에 "펫이 잠을 안 잔다"를 한 시간 넘게 쫓았는데, 상태기는
정상적으로 잠들고 있었고 **선택된 패키지에 잠자는 그림이 없었을 뿐**이었다. 더 정확히는
그 패키지가 애니메이션을 하나만 선언해서 **모든 상태가 같은 5프레임 루프로 떨어지고
있었다.** 밖에서는 보이지 않았고, 코드 어디에도 그 사실을 말해주는 곳이 없었다.

## 1. Roamling이 요구하는 것 — capability 17종

`BehaviorState`(무엇을 하는 중인가)와 `PetCapability`(무엇을 보여줄 것인가)는 다른
축이다. 상태는 17개보다 많고, 여럿이 한 capability로 모인다.

| capability | 어떤 상태에서 오는가 | Petdex 행 |
|---|---|---|
| `idle` | `.idle` | `idle` |
| `moveLeft` / `moveRight` | `.wander` · `.evadePointer` · `.findSleepSpot` · `.travelToInterest` — 진행 방향으로 갈림 | `running-left/right` |
| `sit` | `.sit` (쉬기 직전 앉는 구간) | — |
| `sleep` | `.sleep` | — |
| `stretch` | `.stretch` · `.wake` | — |
| `observe` | `.observe` — 파일을 읽거나 검색하는 중 | `review` |
| `gaze` | `.lookAtPointer` — 커서가 가까이 왔다 | — |
| `work` | `.work` | `running` |
| `paw` | `.waitingForUser` | `waiting` |
| `spark` | `.spark` — 턴이 시작됐다 | `jumping` |
| `celebrate` | `.celebrate` — 턴이 끝났다 | `waving` |
| `fail` | `.sad` | `failed` |
| `caught` | `.caught`, 그리고 `.dragged`의 전환 구간 | — |
| `dragged` | `.dragged` | — |
| `landing` | `.dropped` | — |
| `greet` | `.greet` — 오래 친 세션의 작별, 폰의 아침 인사 | — |
| `thrown` · `thrownLeft` | `.thrown` — 휙 던져져 나는 중 (왼쪽으로 갈 때 `thrownLeft`) | — |
| `dizzy` | `.dizzy` — 떨어진 뒤 정신 차리는 중 | — |
| `nod` | `.nod` — 음악 재생 중 앉아서 고개 까딱 | — |

오른쪽 열이 빈 열둘이 Petdex에 개념이 없는 Roamling 확장이다. 나머지 아홉은 Petdex 행
하나를 그대로 뜻하고, **그 뜻은 우리가 정하지 않는다** — `docs/state-contract.md` 참조.

`PetCapabilityMapping`은 일부러 exhaustive switch다. `BehaviorState`에 case를 추가하면
빌드가 깨진다. 조용히 `.idle`로 떨어지는 걸 한 번 겪었기 때문이다 — `travelToInterest`가
idle 프레임으로 화면을 가로질러 미끄러졌다.

## 2. Petdex/Codex가 주는 것 — state 9종

Petdex의 [`pet-states.ts`](https://github.com/crafter-station/petdex)가 9개 row를
canonical table로 둔다. `hatch-pet` 스킬도 같은 문장을 쓴다 — *"The Codex app contract
currently uses all 9 states."*

```text
idle · running-right · running-left · waving · jumping · failed · waiting · running · review
```

- **격자** v1 = 8열 × 9행, v2 = 8열 × 11행(뒤 2행은 16방향 look pose, 22.5° 간격)
- **셀** 192 × 208 (v1 시트는 1536 × 1872)
- **검증** `submissions-validation.ts`가 8×9 또는 8×11의 **정확한 비율**을 요구한다
- **alias** Codex `model.rs`가 `move_right` · `move_left` · `wave` · `bounce` · `sad`를 받는다

이름은 패키지마다 제각각이 아니다. **고정된 어휘고 Roamling resolver도 그 어휘와 alias를
그대로 알고 있다.**

## 3. 차이 — 어휘가 아니라 개념이다

9종은 **에이전트 활동 상태**다. `running`은 달리기가 아니라 "작업 중"이고, `review`는
검토, `waiting`은 승인 대기, `failed`는 실패다. 터미널 한 구석에 사는 펫에게 필요한
전부다.

Roamling의 펫은 **데스크탑에 산다.** 낮잠을 자고, 앉아서 쉬고, 기지개를 켜고, 손으로
집어 올릴 수 있다. Codex 펫에는 그런 개념이 아예 없다.

```text
Petdex 9종이 채우는 것              Roamling 전용 (규격에 개념이 없음)
  idle          → idle                sit
  running-right → moveRight           sleep
  running-left  → moveLeft            stretch
  running       → work                gaze   (커서 응시)
  review        → observe             caught / dragged
  waiting       → paw                 landing
  jumping       → spark  (턴 시작)
  waving        → celebrate (턴 완료)
  failed        → fail
```

`jumping`과 `waving`을 눈여겨볼 것. **`jumping`은 축하가 아니라 시작 신호고, 완료 신호는
`waving`이다.** 둘을 뒤집어 두면 규격대로 그려진 모든 펫에서 완료 축하가 시작 그림으로
나온다. 실제로 그랬고, `docs/state-contract.md`가 그걸 고친 기록이다.

**그리고 행 단위로는 격자에 빈자리가 없다.** v1의 9행은 9종이 한 행씩 차지하고, v2의
11행은 거기에 look pose 2행이 붙는다. 행을 하나 더 붙이면 8×9/8×11 비율 검증을 통과하지
못한다.

**셀 단위로는 남는다.** 대부분의 행이 8칸을 다 쓰지 않는다 — 현재 Mochi 패키지 기준으로
15칸이 비어 있다. 다만 확장은 그 칸이 아니라 **`roamling.json`이 가리키는 자기 시트**에
두는 편이 낫다 — `pet.json`과 `spritesheet.webp`가 9행 계약 그대로 남고, 확장이 15칸에
묶이지도 않는다.

## 4. 그래서 빌려온다 — 사슬과 출처

capability마다 이름 목록을 평면으로 두면, 대체를 하나 개선해도 다른 곳에 전파되지 않고
같은 폴백을 열네 번 반복해 적게 된다. 그래서 각 capability는 **자기가 무엇으로
degrade되는지**를 지목하고, 이름 목록에는 **그 capability를 뜻하는 이름만** 둔다.
빌려온 것은 전부 사슬을 통해 도착하므로 출처가 정직하게 남는다.

```mermaid
flowchart LR
    sleep --> sit --> idle
    stretch --> idle
    work --> moveRight --> idle
    observe --> idle
    celebrate --> idle
    spark --> celebrate
    greet --> celebrate
    fail --> idle
    moveLeft --> idle
    gaze --> idle
    caught --> paw
    dragged --> caught
    landing --> spark
    thrownLeft --> thrown --> dragged
    dizzy --> fail
    nod --> idle

    classDef borrowed fill:#fde,stroke:#b47
    class sleep,sit,stretch,gaze,caught,dragged,landing,thrown,thrownLeft,dizzy,nod borrowed
```

분홍이 Petdex 규격에 없어서 항상 빌려오는 것들이다. `sit`에 앉은 자세 하나를 알려주면
`sleep`과 `caught`가 같이 좋아진다 — 그게 사슬을 쓰는 이유다.

`resolution(_:)`은 트랙과 함께 출처를 돌려준다.

| 출처 | 뜻 |
|---|---|
| `authored` | 패키지가 그 capability를 자기 이름으로 갖고 있다 |
| `substituted(X)` | X의 그림을 빌려 쓴다. 규격상 예정된 일이지 결함이 아니다 |
| `placeholder` | 관련된 게 아무것도 없어 마지막 수단으로 떨어졌다. **이게 보이면 패키지를 의심한다** |

`placeholder`를 없애지 않고 남긴 이유는, 없애면 펫이 아예 안 그려지기 때문이다. 대신
메뉴에 드러낸다. **오늘 문제는 대체가 일어난 게 아니라 대체가 일어난 걸 아무도 몰랐던
것이다.**

### 대체를 고를 때의 기준

두 번 틀렸고 두 번 다 실제로 움직이는 걸 보고 고쳤다. 남길 만한 교훈이 있다.

- **루프인지 아닌지가 자세보다 중요할 때가 있다.** `caught`에 `jumping`을 붙였더니
  커서가 들고 다니는 내내 반복 재생돼서, 잡힌 게 아니라 제 발로 통통 뛰는 걸로 읽혔다.
  앉아서 위를 올려다보는 `waiting`이 "잡은 손을 쳐다보는" 그림이 되어 훨씬 낫다.
- **`landing`은 반대다.** 착지는 진짜로 hop이라 `jumping`이 맞다. 그래서 `landing`은
  `celebrate`가 아니라 `spark`(= `jumping`)에서 빌린다. 이름이 아니라 **어떤 뜻을 빌리는지**
  를 코드에 적어야 하는 이유가 이것이다 — `celebrate`를 `waving`으로 고치는 순간, 사슬로만
  이어져 있던 착지가 작별 인사로 바뀔 뻔했다.
- 승인 기록의 설명만 읽고 고르지 말 것. 실제로 재생해봐야 한다.

## 5. 실측 커버리지

```text
FatMochi (제거됨, 8×7)            authored 16 / 대체 1 — 던지기가 생기기 전의 값
  트랙: caught · dragged · sitting · sleeping · stretching · landing ·
        idle · running-left/right · failed · celebrate · jumping · review ·
        running · waiting · watching · waving · working
  대체: greet ← celebrate

보리 (내장, 8×9 + 확장 8×8)       authored 20 / 대체 1
  대체: dragged ← caught

Mochi v3 (외부 패키지, 8×9 + 8×3) authored 14 / 대체 7
  대체: dragged ← caught · landing ← jumping · greet ← celebrate ·
        thrown · thrownLeft ← dragged · dizzy ← fail · nod ← idle

표준 9행만 있는 패키지             authored  9 / 대체 12
  대체: caught · dragged · gaze · sit · sleep · stretch · landing · greet ·
        thrown · thrownLeft · dizzy · nod
```

**확장 시트가 간격을 거의 닫았다.** 표준 아홉 행은 `idle` · 걷기 둘 · `celebrate` ·
`spark` · `fail` · `paw` · `work` · `observe` 아홉을 준다. 확장 시트가 `gaze` · `sleep` ·
`caught` · `sit` · `stretch` 다섯을 더해 열넷이 되고, 남는 둘은 의도된 대여다 —
`dragged`는 `caught`와 물리적으로 같은 상황이고, `landing`은 진짜로 hop이라 점프 프레임이
맞는 그림이다. 내장 빌드는 그 `landing`을 점프 셀에서 역순·논루프로 다시 타이밍한 자기
트랙으로 들고 있어서 하나가 더 authored다. 내장 보리의 넷째 확장 행은 새 capability가 아니라
`celebrate`를 자기 그림으로 답하는 것이고(전에는 `waving` 행), 둘째 행 뒤쪽 네 칸의 `greeting`이 하나를, 구르기(양쪽)·어지러움이 셋을, 마지막 줄의 끄덕끄덕이 하나를 더해 스물이다. 이 값들은
`Tests/RoamlingLogicTests/PetLogicTests.swift`가 고정한다.

FatMochi가 `greet` 말고 전부인 이유는 **Petdex 규격을 따르지 않기 때문이다.** 8×7에 Roamling
자체 행 배치를 쓰고, 없는 에이전트 상태(review·waiting·jumping 등)는 팩토리가 idle과
걷기에서 합성해 채운다. 정확히 반대편이 비어 있고, 그 반대편은 합성으로 메울 수 있다.

## 6. Roamling 전용 펫을 만든다면

선택은 셋이다. 가운데가 나중에 생겼고, 대개 그게 맞다.

| | Petdex 규격 그대로 | 별도 확장 시트 + `roamling.json` | 행을 늘린 Roamling 확장 |
|---|---|---|---|
| 격자 | 8×9 또는 8×11 | **`pet.json`은 8×9 그대로**, 확장은 자기 시트 | 자유 (`frame`으로 선언) |
| 갤러리 제출 | 가능 | **가능** (`pet.json`이 규격 그대로) | 불가 |
| sleep·sit·gaze·caught | 영구 대체 | 진짜 그림 | 진짜 그림 |
| 만드는 비용 | 9행 | 9행 + 확장 행 | 14~15행 |

**Mochi v3가 가운데 방식이고, 이게 대개 맞다.** `roamling.json`이 자기 `spritesheetPath`와
`frame`을 선언하면 확장 그림은 그 시트에 산다. `pet.json`과 `spritesheet.webp`는 9행 계약
그대로 남아 Petdex 검증을 통과하고, Codex는 선언하지 않은 이름을 그냥 보지 못한다.

인덱스는 두 시트를 하나로 이어 센다 — 패키지가 8×9면 72번이 확장 시트의 첫 칸이다.
**그래서 한 트랙이 두 시트를 섞을 수 있다.** Mochi v3의 `gaze`가 그 경우로, 확장 시트에
새 그림을 그리는 대신 표준 `review` 행(64~69)을 커서 거리에 따라 다시 타이밍한다.

표준 9행이 쓰지 않는 빈 셀(Mochi 기준 15칸)에 넣는 것도 같은 방식으로 되지만, 확장이
15칸에 묶인다. Mochi v3는 `stretching` 한 행만으로 8칸을 쓰므로 별도 시트를 택했다.

행까지 늘린다면 이렇게 구성하는 걸 권한다. 앞 9행을 규격 순서 그대로 두는 것이 핵심이다 —
그러면 같은 시트를 잘라 Petdex용 8×9를 그대로 뽑아낼 수 있다.

```text
row  0  idle            ┐
row  1  running-right   │
row  2  running-left    │
row  3  waving          │ Petdex 9종, 순서 유지
row  4  jumping         │ (여기까지 잘라내면 그대로 규격 패키지)
row  5  failed          │
row  6  waiting         │
row  7  running         │
row  8  review          ┘
row  9  sleeping        ┐ Roamling 전용
row 10  sitting         │ sitting이 있으면 sleep 대체도 같이 좋아진다
row 11  gaze            │ 커서를 오래 응시하는 그림. Petdex에 개념이 없다
row 12  stretching      │
row 13  caught          │ dragged는 caught에서 degrade되므로 선택
row 14  landing         ┘ jumping과 충분히 다르면 그릴 값어치가 있다
```

우선순위는 **sleeping → sitting → gaze → caught → stretching → landing** 순이다. 앞의
둘이 체감이 가장 크고(펫이 하루 대부분을 쉬면서 보낸다), `gaze`는 커서가 다가올 때마다
쓰이므로 빈도가 높다. landing은 `jumping`으로 대체해도 크게 어색하지 않다.

### 매니페스트

`pet.json`은 Codex `model.rs`가 decode하는 모양 그대로다. 프레임 인덱스는 `row * columns
+ column`이고, **인덱스를 반복해 정지 구간을 만들 수 있다.**

**단 그 트릭이 통하는 곳은 Roamling과 Codex뿐이다.** Petdex 데스크탑 렌더러
(`sprite.zig`)는 매니페스트 타이밍을 읽지 않고 행마다 고정된 프레임 수와 길이로 **앞
N칸만** 재생한다.

```text
idle 6 · running-right 8 · running-left 8 · waving 4 · jumping 5
failed 8 · waiting 6 · running 6 · review 6
```

N보다 많이 그리면 뒤는 아무도 못 보고, 적게 그리면 빈 칸이 한 프레임 깜빡인다. **행별
프레임 수는 협상 대상이 아니다.** 뒤집어 말하면 **각 행의 뒤쪽 빈 칸은 어느 소비자도
읽지 않으므로**, 거기에 Roamling 확장 행을 넣는 것은 양쪽에서 안전하다.

```json
{
  "id": "mochi",
  "displayName": "Mochi",
  "description": "…",
  "spritesheetPath": "spritesheet.webp",
  "frame": { "width": 192, "height": 208, "columns": 8, "rows": 14 },
  "animations": {
    "idle":     { "frames": [0,0,0,0,0,0,0,0,0,0,0,0,1,2,3,4,5], "fps": 10, "loop": true },
    "sleeping": { "frames": [72,73,74,75], "fps": 2, "loop": true },
    "landing":  { "frames": [104,105,106,107], "fps": 12, "loop": false }
  }
}
```

- `loop: false`는 한 번만 재생하고 마지막 프레임에 머문다. 착지·잡힘처럼 **되돌아오지
  않는 동작**에 쓴다. 잡힌 채로 들려 다니는 `dragged`는 반대로 루프여야 한다.
- `fallback`으로 다른 트랙 이름을 지목할 수 있다. 프레임이 빈 트랙은 fallback을 따라간다.
- 선언하지 않은 행은 **존재하지 않는 것과 같다.** 오늘의 사건이 정확히 이것이었다.

규격 밖 이름은 `pet.json`이 아니라 `roamling.json`에 두고, **그림도 자기 시트에 둔다.**

```json
{
  "schemaVersion": 1,
  "spritesheetPath": "roamling.webp",
  "frame": { "columns": 8, "rows": 2 },
  "behaviors": { "sleep": "sleeping", "gaze": "gaze" },
  "animations": {
    "sleeping": { "frames": [72, 73, 74, 75], "fps": 2, "loop": true },
    "gaze":     { "frames": [76, 77],         "fps": 1, "loop": true },
    "landing":  { "frames": [34, 35, 36],     "fps": 8, "loop": false }
  }
}
```

프레임 인덱스는 패키지 격자 끝에서 **이어진다** — 8×9면 72번이 확장 시트의 첫 칸이다.
그래서 트랙이 두 시트를 섞어도 되고, 위 `landing`은 패키지의 점프 프레임을 그대로 빌려
새로 그리는 게 없다.

셀 크기는 패키지의 것을 쓴다. 확장 격자에는 열·행 수만 적는다.

이 방식이면 `pet.json`과 `spritesheet.webp`가 **9행 계약 그대로** 남는다. 빈 칸을 쓰는
방법도 동작하지만 확장이 15칸으로 묶이고, 갤러리 검증기가 선언되지 않은 칸을 들여다보는지
확인된 바가 없다.

### 그림 규칙

`docs/art/mochi-animation-handoff.md`의 불변식이 그대로 적용된다. 요약하면:

- 프레임마다 **전신을 한 장으로** 새로 그린다. 눈·발만 생성해 붙이는 patch 금지
- 한 strip 안에서 canvas·scale·ground line·body center 고정
- 프레임의 visible pixel은 하나의 connected component. 떨어진 조각이 있으면 수선하지
  말고 그 프레임을 재제작한다
- 왼쪽 걷기는 승인된 오른쪽의 full-frame mirror

같은 문서 109행에 **SLEEP strip 프롬프트가 이미 적혀 있다** — 4프레임, 웅크린 자세,
눈 감은 채 들숨/날숨, 지면 접촉 고정.

### 리메이크 규격

기존 시트를 재서 나온 값이다. 목표를 감으로 정하지 않기 위해 숫자로 남긴다.

```sh
./scripts/pyimg.sh scripts/pet_qa.py <sheet-or-frames> --baseline 176 --allow-airborne 4
```

| 항목 | 목표 | 2026-08-30 기존 시트 |
|---|---|---|
| baseline | 전 행 공통 176, 편차 0 | 158~176 |
| ground contact | 걷기 포함 모든 행에서 발이 baseline에 | 걷기 행이 18px 떠오름 |
| detached component | 프레임당 1개, 1px도 불허 | 57프레임 중 22프레임 위반 |
| 중심 x | 95.5 ± 1px | 94~98 (거의 통과) |
| visible height | idle 145 기준, 행별 목표 명시 | 104~147 |

걷기 행의 18px 흔들림이 `docs/history/research.md`에 기록된 **"펫이 떠 보인다"**의 정체다.
`jumping`만 baseline 이동이 허용되지만, **시작·끝 프레임은 176으로 복귀**해야 idle로
이어질 때 튀지 않는다.

1px 조각 22프레임은 chroma 배경을 키잉한 잔여물이다. 생성 단계에서 투명 배경을 받으면
이 단계가 통째로 사라진다.

### PixelLab

**공식 경로는 MCP다.** `https://api.pixellab.ai/mcp/docs`가 도구 문서고, 설정은 Bearer
헤더 하나라 OAuth 흐름이 없다.

```json
{ "mcpServers": { "pixellab": {
    "url": "https://api.pixellab.ai/mcp",
    "transport": "http",
    "headers": { "Authorization": "Bearer <token>" }
}}}
```

`api.pixellab.ai/v1`은 **deprecated**다. 거기서 읽은 제약(skeleton 3프레임 윈도우,
`animate-with-text` 64×64 고정, 200×200 상한)은 MCP에 적용되지 않는다. v2 REST도 있고
(`https://api.pixellab.ai/v2/llms.txt`) MCP에 없는 기능이 필요할 때만 쓴다.

우리에게 중요한 것 셋:

- **`body_type='quadruped', template='cat'`** — 고양이 템플릿이 있다. `view='side'`가
  눈높이 시점이고, `n_directions=8`이라 걷기 좌우를 mirror가 아니라 생성으로 받는다.
- **캔버스 비율이 우리와 거의 같다.** 문서가 "character 크기의 약 1.4배 캔버스"라고
  적는데, 기존 Mochi가 192×208 셀에 145px라 208/145 = 1.43이다. `size≈144`면 우리 셀
  근처로 떨어지므로 억지로 맞출 필요가 없다.
- **정체성이 규율이 아니라 구조로 유지된다.** character 객체 하나에서 모든 애니메이션이
  파생되고, `create_character_state`는 8방향 전부에 편집을 일관되게 적용한다. 프롬프트로
  정체성을 붙잡으려다 실패한 것이 이 저장소의 아트 결함 목록이다.

sleep처럼 템플릿에 없는 동작은 **보간 모드**로 만든다. `animate_character(mode='v3')`에
`custom_start_frame_url`과 `end_frame_url`을 주면 두 포즈 사이를 채운다. 웅크린 자세를
`create_character_state('curled up sleeping')`으로 한 번 얻어 끝 프레임으로 쓰는 그림이다.

작업은 **비동기다.** 도구는 job id를 즉시 돌려주고 2~5분 뒤 완료되므로 `get_character`로
폴링한다. 다운로드는 `/mcp/characters/{id}/download`이고 UUID가 곧 열쇠라 인증이 없다.

#### 아직 확인 안 된 것

- **`cat` 템플릿의 애니메이션 목록.** 문서에 없고 `get_character()`로만 보인다.
  여기에 sleeping/sitting이 있으면 우리 부족분의 절반이 그냥 채워진다.
- **비용.** template 애니메이션은 1 generation/direction이고, v3 커스텀은 크기에 따라
  올라간다(144px면 대략 2~4/direction). 13행을 한 방향씩 잡으면 대략 35~45
  generations다. 무료 티어 한도는 v1 시절 기록(40회)뿐이라 재확인이 필요하다.

그래서 **첫 수는 목록 확인이다.** 크기는 목록을 보는 데 상관없으므로 기본값으로 싸게
만들어 `get_character`를 읽고, 그 뒤에 실제 크기로 다시 만든다.

```python
create_character(body_type='quadruped', template='cat', view='side')
get_character(character_id)   # cat 템플릿 애니메이션 목록
```

프레임을 개별로 받아도 **ground line과 body center는 여전히 우리 책임이다.** 서로 다른
애니메이션 사이의 baseline 일치는 보장되지 않으므로, 행마다 위 QA 게이트를 통과시킨 뒤
아틀라스에 합성한다.

### Antigravity Gemini 4 Neon — 지금 쓰는 경로 (2026-11-29)

PixelLab MCP는 붙어 있지 않다. 사용자가 낸 경로는 Paseo의 Antigravity 제공자 `antigravity/gemini-4-neon`이고, 그 에이전트
안의 `generate_image` 도구가 그린다(밑의 이미지 모델 이름은 드러나지 않는다). 첫 시험의 기록과 표는 `docs/walk-sound-colour-design.md` 3.6.

**쓰는 범위 (사용자 2026-11-29).** 새 그림 — 추가 동작 줄, 방 소품 — 에만 쓴다. **네온으로 지금 시트를 다시 그리지 않는다**
(보리 시트는 2026-12-22에 네온이 아니라 도형 좌표로 그리는 스크립트로 다시 그렸다 — R34). 시험해 보니
네온은 우리 그림체와 해상도를 흉내 낼 뿐 더 낫지 않았고(아래), 다시 그리면 승인 이력·쌀 색칠 표·렌더 해시를 전부 다시 해야 한다.

**부탁하는 법.** 이 작업 공간의 하위 에이전트로 만든다(`create_agent`에 작업 공간을 주지 않음, auto 모드). 참고 그림은 시트 칸을
잘라 **초록 바탕에 nearest로 키워** 준다. 지시에는 전신 한 장, flat `#00FF00`, 하나로 이어진 도형, 글자 없음, **후처리 금지**(원본을
평가해야 하므로), 출력 폴더 밖 파일 금지, 쓴 프롬프트를 파일로 남기기를 넣는다.

**받은 뒤 — 함정과 절차.**

- **원본은 1024×1024 JPEG다.** PNG로 저장해 와도 이미 손실 뒤다. 배경이 (5,247,3)~(12,242,11)로 흔들리므로 키잉은 정확한
  `#00FF00` 비교가 아니라 "초록이 빨강·파랑보다 얼마나 큰가"로 한다. 몸에도 잡색이 생겨 칸마다 4,195~4,504색이었다(지금
  쌀 달리기 칸은 680~701색).
- **네온의 한 픽셀은 원본의 약 5px다.** 행마다 같은 색이 이어지는 길이의 최빈값이 5·10이었다(같은 재기로 3배 참고 그림은 3·6·9).
  그러니 리샘플링하지 말고 **5px 격자의 위상을 찾아 칸 안쪽 중앙값을 뽑는다.** 쌀 걷기 한 칸이 155×135로 떨어져 지금 시트와
  같은 크기가 되고, LANCZOS로 줄인 것보다 외곽선이 또렷했다.
- **그 펫의 색으로 맞춘다.** 지금 줄에서 가장 많이 쓴 256색(그 줄 픽셀의 87%)에 맞추면 칸당 190색 남짓이 되고 눈으로는 같았다.
  쌀 9색 칠하기는 색 범위로 분홍과 눈을 가려내므로 빼면 안 된다.
- **참고 그림은 5배로, 원하는 자리에 놓아 준다.** 3배 참고 그림으로 그린 첫 시험은 눈이 14×16px로 지금 쌀(13×15)보다 7% 컸다.
  시트 칸을 nearest 5배로 키워 1024 캔버스의 원하는 자리(바닥 y≈880, 가운데 x≈512)에 놓아 주자 두 칸 모두 136×121로 지금 칸 10과
  **같은 크기·같은 왼쪽 끝(31)·같은 바닥선**이 나왔고 격자 위상도 참고 그림과 같았다. 줄이지 않고 격자 1:1로 뽑으면 끝이다.
- **다리는 글이 아니라 그림으로 준다.** 글로 쓴 "가까운 앞발을 앞으로"는 세 번 고쳐도 반대로 나왔다. 칸마다 다리 안내 그림(가까운
  다리 빨강, 먼 다리 파랑, 들린 발 하나)을 주자 흰 다리·회색 다리의 짝은 맞았다. 들린 발이 몸 앞쪽으로 높이 올라가는 정도의 차이는 남았다.
- **앞 칸을 참고로 주지 않는다.** 02를 01과 함께 그리게 했더니 다리까지 01과 거의 같은 그림이 나왔다. 칸마다 시트 참고 그림과 그 칸의
  안내 그림만으로 따로 그린다 — 크기·자리는 5배 참고 그림이 맞춰 준다.
- **"고쳐 그리기"를 시키지 않는다.** 네온의 하위 에이전트는 다시 그릴 때 직전 시도를 "다리만 옮겨" 편집하는 지시를 스스로 썼다(01의
  최종본이 그렇게 나왔다). 전신을 한 장으로 새로 그린다는 불변식(`docs/art/mochi-animation-handoff.md`)에 걸치므로, 다시 그리기도
  참고 그림에서 새로 그리라고 지시하고 프롬프트 기록으로 확인한다.
- **한도가 있다.** 2026-11-29 두 시험을 합쳐 그림 14장째에서 `RESOURCE_EXHAUSTED`(HTTP 429)로 막혔고 약 4시간 34분 뒤 풀린다고 했다.
  여덟 칸 한 줄을 다시 그리기까지 넣어 그리면 한 번의 한도를 넘는다 — 한도 단위로 나눠 계획한다. 풀린 뒤 15:07에 보낸 6장은 한도 안이었다.
- **참고 그림의 다리 모양에 끌린다 — 다리를 지운 참고 그림을 준다.** 같은 날 네 칸 시험에서 안내 그림의 다리 배치가 참고 그림(시트 칸 10)과
  반대인 칸일수록 다리 좌우가 뒤바뀌거나, 네 발이 다 땅에 붙거나, 다리가 하나 더 생겼다. 칸 10의 행 146 아래를 초록으로 지운 참고 그림을 주자
  든 발이 없던 칸이 고쳐지고 뒷다리 좌우도 바로잡혔다.
- **키가 커지는 칸이 있다.** 두 판 모두 같은 자세(가까운 앞발 듦)에서 귀 끝이 15px 높은 136×136이 나왔다. **`pet_qa.py`는 높이 차이를 실패로
  치지 않는다** — 끝에 찍히는 `visible height` 범위를 직접 본다.
- **디딘 발이 고르게 물러나는지 잰다.** 칸마다 바닥 행에서 발의 가로 위치를 재면(`output/antigravity-neon-test/scripts/paws.py`, 미추적) 걷기
  한 바퀴로 이어지는지가 눈보다 먼저 보인다. 시험의 네 칸은 들린 발의 순서는 맞았지만 디딘 발이 칸 사이에 7px과 22~30px로 들쭉날쭉 움직였다.
- 그 뒤는 위의 "그림 규칙"과 `pet_qa.py`, 쌀이면 새 칸마다 눈·얼굴 표(`docs/walk-sound-colour-design.md` 3.4).

### 확인

- **메뉴 → 펫** 에 로드된 펫의 커버리지가 뜬다. `대체 불가`가 보이면 매니페스트를 의심한다
- 상태를 하나씩 눈으로 확인하기 어려우면 **메뉴 → 진단 기록 복사**로 `pet` 카테고리 전이를
  본다. 상태는 도는데 그림이 안 바뀌는 상황이 이걸로 드러난다
