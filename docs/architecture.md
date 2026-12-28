# Roamling architecture

## Product boundary

Roamling은 agent status overlay가 아니라 desktop creature runtime이다. coding agent는
초기 관심 신호 중 하나일 뿐이다. 따라서 의존 방향은 항상 다음과 같다.

```text
External activity                       Operating system
Claude / Codex / future game/media      AppKit / AX / ScreenCaptureKit
          |                                      |
          v                                      v
    ActivitySource                        PlatformServices
          |                                      |
          +------------ domain values -----------+
                             |
                             v
       Context + Attention + Reaction + Behavior
                             |
                  Movement + DesktopWorld
                             |
                             v
                 PetCapabilities / Renderer
```

결정 로직의 정본은 `rust/roamling-core`이며 OS framework나 product SDK에 의존하지 않는다.
macOS는 UniFFI 바인딩과 `RustCore.swift`, Windows는 Rust 직접 링크, Android는
같은 UniFFI 표면을 JNA로 부른다(그 셸은 비공개 저장소에 있다 — `docs/android.md`). `Sources/RoamlingCore`의 Swift 구현은
포팅 비교 대조군이다. 언어 결정 근거는 `docs/history/windows.md` 3절에 있다.

## Modules

### 공유 코어 (`rust/roamling-core`, Swift 대조군 `RoamlingCore`)

- `Geometry`: `WorldPoint`, `WorldVector`, `WorldRect` (Double, top-left/y-down)
- `DesktopWorld`: immutable display/window/pointer/focus/safe-zone snapshot
- `DisplayTopology`: display graph, seam/portal, continuous route waypoints
- `MovementController`: acceleration, capped speed, arrival/deceleration
- `PointerInteractionModel`: proximity, approach speed, fast-approach detection, escape vector
- `BehaviorController`: explicit creature FSM
- `BasicSafeZonePlanner`: permission-free rest candidates and destination scoring
- `BasicInterestPositionPlanner`: coarse window-edge destination scoring for MVP 1
- `PlacementDirector`: the one decision table for where the pet stands (`docs/placement.md`)
- `ClearanceMap`: runtime-only content exclusion and distance ranking for roaming, seats and rest
- `display_policy`: shared-edge placement margins and committed monitor crossings
- `PetRuntime`: tick orchestration, direct body-click/touch catch, rest rechecks
- `effects::EffectSystem`: bounded visual particles, first emitter = petting hearts.
  `EffectDefinition` sets colour, lifetime, size and rise speed; `EffectFrame` supplies filled polygons
  in pet-width units. No platform types or behavior RNG. `PetLoop.effect_frames` exposes the same
  geometry through additive FFI; Windows `effects.rs` and macOS `PetEffectsOverlay.swift` render it
  in a separate click-through layer. See [effects](pet-effects-design.md).
- `RestConfiguration`: MVP 0.7 idle/sit/wake timing
- `CompanionEvent`, `UserContext`, `ActivitySource`
- `AttentionModel`, `ReactionPolicy`, candidate scoring
- platform protocols containing domain values only

### RoamlingPet

- `PetManifest`: Codex/Petdex package decode and validation
- `PetAsset`: atlas and animation tracks
- `PetCapabilities`: semantic actions used by behavior
- `AnimationResolver`: custom mapping -> aliases -> standard fallback
- `PetAnimationPlayer`: timing only; no source/platform knowledge
- `PetCatalog`: local read-only discovery
- `MascotPetFactory`: authored FatMochi/Mochi atlas 선택 + key-pose emergency fallback
- `PlaceholderPetFactory`: resource failure에도 앱이 뜨는 procedural emergency fallback

### RoamlingSources

- `LoopbackHookReceiver`: source-neutral authenticated localhost HTTP transport
- `ClaudeCodeEventNormalizer`: official hook payload의 lifecycle field만 `CompanionEvent`로 변환
- `CodexEventNormalizer`: Codex command-hook payload의 lifecycle identifier만 normalize
- `ClaudeCodeSource`, `CodexSource`: receiver를 `ActivitySource` async stream으로 노출
- `ClaudeCodeHookInstaller`: user settings를 보존하는 opt-in install/repair/remove
- `CodexHookInstaller`: sibling hook과 기존 `config.toml`/`notify`를 보존하는 user hook installer
- product-specific payload는 이 module 밖으로 나가지 않으며 prompt, tool input/output key를 decode
  model에 선언하지 않는다. **transcript는 한 경우에 한 값만 읽는다** — Codex의 승인 요청을 누가 답하는지
  (`CodexApprovalReviewer` / `roamling-agent`의 `reviewer.rs`). 아래 Codex 절 참조.

**agent가 아닌 activity source도 하나 있다.** 사용자가 지정한 앱에서 일할 때 반응하는
`focus_activity.rs`(Rust core)다. 이 module에는 없는데, 훅도 transport도 payload도 없기
때문이다 — 셸이 0.5초마다 입력 셋(앞에 있는 앱 `app`, 그 앱이 지정 앱인지 `watched`, 마지막 키
입력 후 초 `seconds_since_key`)과 `now`를 넘기면 core가 상태 기계를 돌려
`Vec<StateDeclaration>`을 돌려준다. 셸은 거기에 창 위치만 얹어 `declare_state`를 부른다.

**이쪽은 사건이 아니라 상태다 (2026-09-12).** agent는 "무슨 일이 있었다"를 말하고 지정 앱은
"지금 이렇다"를 매 샘플 다시 말한다. 반응은 선언이 **바뀔 때** 정해지고, 갱신이 2초 끊기면
자동으로 만료한다. 그래서 재발신도, 펫의 상태를 셸이 되먹이는 입력도 없다 — 그 넷
(`dispatched_event` · `arrival_pending` · `pet_resting` · `agent_on_duty`)은 전부 director 안의
사실이었다. 두 종류의 갈림과 낱말은 `docs/state-sources.md`, 흐름은
`docs/behavior-flow.md` §5b.

### RoamlingEngine

- `RoamlingRuntime`: main-actor shell orchestration; applies input ownership from `PetRuntime`
- `PlatformServices`: 런타임이 기계에 닿는 유일한 통로. provider 9개와 좌표계 소스를
  한 값으로 받는다
- `PetOverlayProviding` / `PetOverlayInputHandling`: 런타임이 실제로 부리는 오버레이와,
  오버레이가 world point로 바꿔 돌려주는 입력
- `BasicSafeZoneProvider`: visible-frame corner/Dock candidates (순수 산술)

**window system을 import하지 않는다.** macOS SDK에 AppKit이 있어 컴파일러가 이 규칙을
지켜주지 못하므로 `scripts/test.sh`가 grep으로 막는다. 근거와 게이트는 `docs/history/windows.md` W1.

### RoamlingMac

- `MacPlatform.makeServices()`: 아래 provider들을 조립해 `PlatformServices`를 만드는
  유일한 지점. Windows는 `rust/roamling-win/src/main.rs`에서 Rust 코어와 플랫폼 함수를 조립한다
- `MacDisplayProvider`: `NSScreen` -> display snapshots and coordinate transform,
  그리고 `NSApplication.didChangeScreenParametersNotification` 구독
- `MacPointerProvider`: `NSEvent` global point sampling
- `MacUserIdleProvider`: elapsed time since any local input, without an event tap.
  키보드만 따로 묻는 것도 같은 API의 다른 eventType 하나다 — **무엇을 눌렀는지는 볼 수
  없고 얼마나 지났는지만 나온다**
- `MacWindowProvider`: title/content 없이 frontmost app의 coarse window bounds만 제공.
  앞에 있는 앱의 bundle id와 표시 이름도 여기서 답한다 (`NSWorkspace`, 권한 없음)
- `MacFocusProvider`: Accessibility-backed 캐럿·포커스 창 (MVP 3)
- `MacCaptureProvider`: ScreenCaptureKit downsampled luminance (MVP 4)
- `PetOverlayPanel` / `MacOverlayProvider`: transparent, non-activating, all-Spaces
  sprite window. `NSPoint`를 `WorldPoint`로 바꿔 런타임에 넘기는 것도 여기다
- menu-bar controls and lifecycle

## Domain events, not agent events

```swift
struct CompanionEvent {
    let sourceID: String
    let sourceType: ActivitySourceType
    let timestamp: TimeInterval
    let kind: CompanionEventKind
    let intensity: Double        // clamped 0...1
    let context: UserContext?
    let locationHint: LocationHint?
    let metadata: [String: ScalarMetadata]
}
```

`metadata`는 scalar만 허용하며 core가 그 key를 분기하지 않는다. source adapter가
Claude/Codex payload를 일반 event로 정규화한다. `ActivitySource`는 event stream을
내놓고 product-specific detail은 adapter 안에서 끝난다.

**"agent events"가 아니라 "domain events"라는 것이 값을 하는 자리가 여기다.** 지정 앱
source는 훅도 세션도 도구 호출도 없다. 처음 붙일 때(2026-09-11)는 사건형으로 붙여서
`activityStarted` · `highIntensity` · `attentionRequired` · `achievement` · `activityEnded`를
그대로 썼고, 늘어난 kind는 `present` 하나였다 — 걸어와서 아무것도 안 입고 앉는 kind가 없었기
때문이다. **새 source를 붙이는 비용이 이 문서가 주장하는 만큼이라는 첫 번째 실측이었다.**

**그리고 그 실측이 두 번째 답을 줬다 (2026-09-12).** 어휘는 맞았지만 **모양**이 틀렸다. 사건형
파이프라인(attention 점수 · dwell · 쿨다운 · 도착 반응 1회)에 상태를 실어 나르려니 source에
우회 코드가 열 개 붙었다. 그래서 director에 상태 층을 하나 더 뒀다 — `source_state.rs`. 사건형
경로는 그대로고, 지정 앱·영상·게임처럼 "지금 이렇다"를 말하는 source는 그쪽으로 간다.
`CompanionEventKind::present`는 이제 아무도 만들지 않지만 지우지 않았다(kind가 FFI를 인덱스로
건너서 differential 픽스처 10개가 위치로 이름을 부른다). 새 kind는 여전히 표의 **끝에만** 붙는다.

**`sourceType`을 읽는 규칙이 하나 생겼다 (2026-09-11).** Swift에만 있던 필드였고 Rust로 넘어올 때
버려졌다 — 읽는 규칙이 없었기 때문이다. 이제 director가 **agent가 자리를 지키는 동안 다른 source를
막는다**(술어는 `ActivityDirector::agent_on_duty`). 점수로는 표현할 수 없었다: 지정 앱의 첫 키
입력 점프는 방금 시작된 agent 턴과 이력 여유 안에서 비겨 밀렸고, 갸웃(긴급)은 일하는 agent 자리를
곧바로 뺏었다. attention 자체(점수 · 이력 여유 · dwell · 쿨다운)는 그대로다 — 상태형 source는
attention을 아예 거치지 않고, 사건형 후보 목록에서 `system`을 빼는 갈래(`candidates`)는 남아
있지만 지금 `system` 이벤트를 만드는 것은 아무것도 없다. 그래서 differential 픽스처와 녹화 세션이
그대로 통과한다. Rust `CompanionEvent::new`의 기본값이 `Agent`인 이유도 같다(훅에서 온 기존
호출부가 전부 agent다). `custom(String)`의 문자열은 규칙이 읽지 않으므로 FFI 경계에서 버린다.
흐름은 `docs/behavior-flow.md` §5b.

MVP 1의 Claude transport는 `127.0.0.1:47831`에만 bind하고 임의 생성 token을
`X-Roamling-Token` header로 확인한다. user가 menu에서 설치를 선택하기 전에는 Claude
settings를 변경하지 않는다. installer는 각 event에 Codex 쪽과 같은 모양의 command
handler를 병합한다. handler는 stdin payload를 curl로 loopback에 넘기고 `|| true`로
실패를 삼킨다(Windows는 `; exit 0` — `docs/windows.md` "에이전트 훅 출력"). 처음 쓰던 native `http` handler는 Roamling이 꺼져 있을 때 session 종료마다
hook error를 노출했고, command handler는 companion이 없어도 agent에게 아무것도 보이지
않는다. 재설치는 자기 handler만 교체하고 제거도 signature가 일치하는 Roamling handler만
삭제한다. 옛 `http` handler도 같은 signature로 인식하므로 실행 시 조용히 교체된다.
Roamling response는 빈 204라 agent decision에 관여하지 않는다.

HTTP body에는 Claude Code가 event별 상세 payload를 함께 보낼 수 있지만 decoder가 읽는
필드는 `session_id`, optional `prompt_id`, `hook_event_name`, notification 분류뿐이다.
request buffer는 1 MiB로 제한하고 event 생성 직후 폐기하며 disk/log/metadata에는
원문을 남기지 않는다. 이 상한은 속도가 아니라 인증 전 메모리 바운드다. token 검사는
body가 다 도착한 뒤에 하므로, 상한이 없으면 token을 모르는 local 프로세스도 임의 크기
버퍼를 잡게 만들 수 있다. 1 MiB는 curl이 `Expect: 100-continue`를 붙이기 시작하는
지점이기도 하다. receiver는 `100 Continue`를 보내지 않으므로 그보다 큰 payload는
상한을 올려도 어차피 도착하지 않는다. 나중에 1 MiB보다 큰 payload가 필요해지면 상한만
올려서는 안 된다. header 단계에서 token을 먼저 검증하도록 `parse`를 둘로 나눠 인증 전
버퍼링을 없애고, installer의 curl에 `--header 'Expect:'`를 추가해야 한다. 이때 Codex는
hook trust 재승인이 필요하다.

MVP 2의 Codex transport는 user가 명시적으로 설치한 `~/.codex/hooks.json` command
handler가 stdin JSON을 `/usr/bin/curl`로 `127.0.0.1:47832`에 전달한다. 별도 token,
동일한 1 MiB request limit, 빈 204 response를 쓴다. 0.15초 connect timeout과 0.3초
total timeout 뒤 실패를 삼키므로 Roamling이 꺼져 있어도 Codex turn을 중단하지 않는다.
installer는 `config.toml`을 열거나 수정하지 않으므로 이미 설정된 legacy `notify`와
공존한다. Codex의 hook trust prompt는 자동 승인하지 않는다.

Codex decoder가 읽는 값은 `session_id`, optional `turn_id`, `hook_event_name`, `tool_name`, 그리고
`transcript_path`다. Codex가 stdin에 함께 넣는 cwd, prompt, model, tool input/output, assistant message는
decode model과 metadata에 없다.

**`transcript_path`는 질문 하나에만 쓴다 — 이 승인 요청을 누가 답하는가** (사용자 결정 2026-09-19,
`docs/requests.md` B8). Codex는 `PermissionRequest` 훅을 요청을 라우팅하기 **전에** 부르고 payload에 승인
주체를 넣지 않는다(openai/codex #23465 · #28833). 자동 검토 세션에서는 그 요청 대부분이 사용자에게 가지
않으므로, 그대로 두면 펫은 도는 내내 아무도 기다리지 않는 승인을 기다린다. 세션 기록의 `turn_context`
줄에 `approvals_reviewer`가 있어서 그 값만 읽는다:

- `"turn_context"`라고 적힌 줄만 JSON으로 풀고, 그 줄에서 `turn_id`와 `approvals_reviewer`만 본다. 메시지·
  도구 출력이 든 나머지 줄은 풀지 않고 건너뛴다. 아무것도 저장하지 않는다(같은 턴의 다음 요청을 위한
  답 하나만 메모리에 둔다).
- 경로는 요청으로 들어오므로 **`~/.codex`(`CODEX_HOME`) 아래의 `.jsonl`만 연다.** 링크와 `..`은 풀어서 본다.
- 묻는 턴은 가장 새 턴이라 파일 끝에서부터 1 MB · 16 MB · 전체 순으로 읽는다. 256 MB를 넘으면 읽지 않는다.
- 값이 `auto_review`나 `guardian_subagent`면 그 `PermissionRequest`는 이벤트가 되지 않는다. **알 수 없으면
  (경로 없음 · 못 읽음 · 줄 없음) 사용자 대기로 둔다** — 틀릴 거면 묻는 쪽으로 틀린다.
- **못 아는 것:** 자동 검토자가 판단을 못 해 사용자에게 되묻는 순간. 그것을 알리는 훅이 없다. 자동 검토
  세션에서는 그 질문도 같이 가려진다 — 알고 고른 것이다. Claude/Codex listener는 transport만
공유하며 product event mapping은 각 adapter에 남는다.

## Context

`UserContext`는 source와 독립적이다.

```text
signals from focus / idle / playback / future telemetry
                         |
                         v
                  ContextResolver
                         |
      working | gaming | watchingMedia | browsing | idle
```

MVP 0.7은 system-wide input idle duration을 rest trigger로만 사용한다. MVP 2의 Claude와
Codex adapter는 자기 event에 `.working` hint를 붙이지만 여러 signal을 합치는
ContextResolver는 아직 활성화하지 않는다.
Context가 source 이름에서 직접 결정되지 않으므로, 같은 game event도 fullscreen,
focus, media playback 상황에 따라 다른 reaction budget을 가질 수 있다.

## AttentionModel

후보별 base priority의 초기값은 다음과 같다.

| event | priority |
| --- | ---: |
| attention required | 100 |
| negative/failure | 90 |
| major achievement | 80 |
| achievement/positive | 65 |
| active work | 50 |
| background/calm | 30 |
| idle | 0 |

최종 score는 priority, intensity, recency, location confidence를 합친다. 현재 target은
minimum dwell 동안 유지된다. 새 후보는 hysteresis margin을 넘을 때만 교체하고,
방금 떠난 source는 cooldown을 받는다. attention/failure처럼 urgent한 event만 dwell을
깨는 것이 가능하다. Runtime은 source별 최신 event를 보관하고 선택된 event만 behavior에
전달한다. terminal event 뒤에는 다음 active source를 pending target으로 넘긴다. 이 구조가
monitor 왕복을 막는다.

## ReactionPolicy

policy 입력은 event kind/intensity, context, current behavior, cooldown, personality다.
출력은 `CompanionReaction`이지 animation 이름이 아니다.

```text
achievement(0.2) -> glance / paw / small celebrate (weighted)
achievement(0.9) -> celebrate, occasionally large celebrate
setback          -> fail/sad, context에 따라 짧게
attention        -> observe/paw, 반복 cooldown 적용
```

random unit을 호출자가 주입할 수 있게 하여 테스트를 deterministic하게 만든다.
gaming/media context의 reaction budget은 낮추고 중앙 회피를 강화할 수 있다.
MVP 2 runtime은 실제 event에서 이 policy를 호출한다. 0.15 미만의 routine positive event는
attention 후보와 visible reaction에서 제외해 tool 하나가 끝날 때마다 움직이지 않게 한다.

## Pet runtime and capability resolution

Behavior는 `perform(.sleep)`처럼 semantic capability만 요청한다.

```text
requested capability
    -> roamling.json explicit mapping
    -> capability authoredNames (sleeping, sitting, gaze, ...)
    -> capability petdexState의 행 이름 + Codex alias
    -> borrows가 가리키는 capability로 한 단계 내려가 반복
    -> idle
```

후보 목록은 손으로 쓰지 않고 capability의 선언에서 생성한다. `PetCapability`의 21종 중
9종은 `petdexState`로 Petdex 행 하나를 지목하고, 나머지 12종은 Petdex에 개념이 없어
`borrows`로 내려간다. 자세한 근거는 `docs/state-contract.md`.

예:

```text
sleep      -> sleeping -> (sit) -> idle
work       -> working / typing -> running -> idle
observe    -> observe -> review -> idle
celebrate  -> celebrate -> waving -> idle
greet      -> greeting -> (celebrate) waving -> idle
spark      -> spark -> jumping -> idle
landing    -> landing -> (spark) jumping -> idle
thrown     -> thrown -> (dragged) -> (caught) -> (paw) waiting -> idle
dizzy      -> dizzy -> (fail) failed -> idle
nod        -> nodding / nod -> idle
gaze       -> gaze / watching -> idle
caught     -> caught -> (paw) waiting -> idle
```

`celebrate`가 `waving`을 집는 것이 핵심이다. Petdex에서 `jumping`은 턴이 **시작**될 때
재생되는 행이고 완료 신호는 `waving`이다. 이름이 비슷해 보인다는 이유로 `jumping`을 먼저
두었던 동안, Roamling은 규격대로 그려진 모든 펫에서 완료 축하에 시작 그림을 썼다. 내장 보리는
첫 후보인 자기 `celebrate` 트랙(확장 시트의 1.2초 만세)으로 답한다. 작별과 아침 인사는 완료가 아니라서
`greet`로 따로 나가고, 한 발 그림이 없는 펫에서는 `celebrate`를 빌린다.

v2 pointer look은 0°=up, 90°=right인 16방향 frame으로 quantize한다. deadzone에서는
idle을 사용한다. v1 pet은 look row가 없어도 idle/review fallback으로 정상 동작한다.

Petdex row는 완성 동작을 담는 frame slot이다. renderer가 한 장을 위아래로 흔들어 걷는
규격이 아니므로, 발·몸통·꼬리의 변화는 pet 제작자가 각 frame에 그린다. Roamling의
standard package loader도 atlas frame을 그대로 재생하며 임의 관절 animation을 합성하지
않는다. Built-in FatMochi와 Mochi의 7-row atlas는 현재 MVP에서 필요한 authored 동작을
담는 내부 resource이고, 외부 Petdex v1/v2 package 계약을 바꾸지 않는다.

### Optional Roamling extension

표준 package를 수정하지 않고 root에 `roamling.json`을 선택적으로 추가한다.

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

확장 frame은 **자기 sheet에 산다.** `pet.json`과 `spritesheet.webp`는 9행 계약 그대로
남으므로, gallery 검증기가 선언되지 않은 cell을 어떻게 보는지 물을 일이 없다.

index는 package 격자 끝에서 **이어진다.** 8×9 package라면 72번이 확장 sheet의 첫 cell이다.
따라서 track의 frame list는 자기가 어느 sheet를 읽는지 알 필요가 없고, 둘을 섞어도 된다 —
위 `landing`이 package의 jump frame을 그대로 빌려 쓴다.

cell 크기는 확장 격자에 다시 적지 않는다. package의 것을 쓴다. 두 배율로 그려진 pet은 한
pet이 아니고, 선언한 격자와 픽셀 수가 어긋나는 sheet는 거부한다.

`behaviors`는 capability를 track 이름에 직접 붙인다. 확장 animation은 package 자신의 것
**다음에** 설치되므로 track을 더할 수도, 하나를 고쳐 쓸 수도 있다. unknown behavior/key는
무시하고, mapping이 가리킨 track이 없으면 표준 fallback으로 돌아간다. 모르는
schemaVersion은 warning 한 줄만 남기고 무시하며 pet은 9행 그대로 그려진다. 이 파일이
없을 때가 가장 중요한 compatibility path다.

## DesktopWorld and coordinates

Core world는 모든 display를 하나의 top-left/y-down logical-point plane으로 표현한다.
negative x/y도 허용한다. `NSScreen`, backing pixel, `CGDirectDisplayID`는 platform
snapshot 생성 뒤 core에 남지 않는다.

```text
Mac AppKit point (bottom-left/y-up)
               |
       DesktopCoordinateSpace
               |
Core WorldPoint (top-left/y-down)
```

`visibleFrame`은 wander destination과 drop clamp에, full `frame`은 display seam/path에
사용한다. display hot-plug notification을 받으면:

1. 새 snapshot과 transform을 만든다.
2. 현재 core point를 새 transform에 무작정 재해석하지 않고, 기존 AppKit screen point를
   새 world로 변환한다.
3. live display 밖이면 가장 가까운 visible frame으로 clamp한다.
4. active path를 취소하고 re-plan한다.

### Cross-display path

각 display는 graph node다. rectangle이 맞닿으면 overlap midpoint를 seam portal로,
떨어져 있으면 두 rectangle의 closest boundary points를 exit/entry portal로 쓴다.
route는 다음 waypoint를 가진다.

```text
current -> exit A -> entry B -> ... -> destination
```

gap에서도 좌표는 연속적으로 진행한다. 실제 panel은 물리적 display가 없는 구간에서
잠깐 보이지 않을 수 있지만 entry로 순간이동하지 않는다. 위/아래, 부분 seam, 음수
origin, disconnected layout을 같은 planner가 처리한다.

## Movement

복잡한 physics engine 대신 seek/arrival controller를 쓴다.

- 기본 wander speed는 40 logical pt/s이고 acceleration 제한이 있다.
- destination 근처에서는 `sqrt(2*a*d)` 기반으로 감속한다.
- animation direction은 velocity의 x sign으로 결정한다.
- evade speed도 hard cap을 가진다.
- pointer가 떠나면 즉시 무작위 이동으로 튀지 않고 짧게 안정된 뒤 wander한다.

MVP 0/0.5 기본 pacing은 한 이동 뒤 약 8.4–17.4초 idle이며, 같은 display의 한 leg는
최대 약 520pt로 제한한다. 다른 display를 선택할 기본 확률은 46%이고 목적지는 target
display 경계에서 너무 멀지 않은 곳으로 잡는다. 이 조합은 계속 걷는 인상을 줄이면서도
실제 display exploration이 보이게 한다. 이 idle은 sleep/safe-zone behavior가 아니다.

wander 목적지는 display edge/lower safe area에 편향시키되 hard-coded corner 하나가
아니다. Sleep destination도 `BasicSafeZonePlanner`의 candidate를 기존 movement planner에
넣으므로 별도 이동 시스템을 만들지 않는다.

## Behavior FSM

```text
idle <-> wander
  |        |
  +-> lookAtPointer -> evadePointer --+
                     |                 |
                     +-> caught -> dragged -> dropped -> idle

idle -> sit -> findSleepSpot -> sleep
  ^                              |
  +---- stretch <- wake <---------+ meaningful input

wake -> travelToInterest -> observe
                            | work / attention / celebrate / sad
```

MVP 0.7까지 idle, wander, look, evade, caught, dragged, dropped, sit, findSleepSpot,
sleep, wake, stretch를 실행한다. MVP 1은 Claude source에 대해 travelToInterest, observe,
work, waitingForUser, celebrate, sad를 활성화했다. MVP 2는 같은 state를 Codex source에도
사용하고 `AttentionModel`과 확률형 `ReactionPolicy`를 runtime에 연결한다. transition은
UI event handler에 흩어놓지 않고 pure controller에서 검증한다.

## Pointer interaction and non-interference

초기 configuration(모두 settings로 이동 가능):

```text
distance > 170 pt       ignore
100...170 pt            look
50...100 pt             slow evade
< 50 pt                 faster evade
fast closing < 74 pt    seated approach reaction for 0.35 s
body click             catch directly, regardless of approach speed or movement/work
```

단순 pointer speed가 아니라 이전 distance와 비교한 closing speed도 사용한다. 따라서
pet 근처에서 옆으로 빠르게 움직였다고 접근 반응이 켜지지 않는다. evade velocity는 pet에서 pointer
반대 방향이며 cap을 넘지 않는다. 기본 fast-approach threshold는 pointer speed
380pt/s와 closing speed 약 182pt/s다. catch radius를 fast-evade radius보다 넓게 두어
앉아 있는 펫의 접근 반응을 구분한다. 이 창은 실제 클릭의 전제가 아니다. `pointer_down`은
`touch_down`과 같은 직접 접촉 검증을 쓰며, 이동·작업·경계 통과 중에도 클릭으로 잡을 수 있다.
일반 응시 제한과 숨김·상호작용 끔·이미 잡힌 상태의 처리는 `docs/behavior-flow.md` 4절을 따른다.

연결된 display seam에 계속 밀리면 현재 위치에서 약 320pt 안의 portal을 골라 현재
display 안전 경계를 따라간 뒤 이웃 display 안쪽까지 짧은 evade route를 만든다. 실제
gap이 있는 display는 이 경로의 후보에서 제외하므로
pointer evade가 보이지 않는 공간을 순간이동하지 않는다. 일반 wander만 기존의 연속 gap
route를 사용할 수 있다.

입력 소유권은 `PetRuntime::finish_tick`이 결정하고 셸이 창에 적용한다.

```text
pointer outside pet -> window click-through
pointer over pet AND interactions enabled AND visible -> interactive (except click-reaction playback)
mouseDown          -> caught
mouseDragged       -> caught intro를 끝낸 뒤 dragged; global pointer point로 panel 이동 + paw cycle 반복
mouseUp after drag -> nearest visible frame clamp, dropped, click-through
mouseUp after click -> 즉시 click-through, caught intro + 짧은 네 발 loop 1회, dropped
```

window는 sprite 크기다. macOS는 `PetOverlayView.containsPet`의 ellipse가 투명 margin을
제외하며 기본 hit scale은 1.12이고 window bounds보다 커지지 않는다. Windows는
`main.rs::tick`의 몸체 사각형 판정과 layered window의 투명 픽셀 처리를 사용한다.
향후 alpha-mask hit test를 추가해도 이 ownership은 바뀌지 않는다.

`RuntimeTuning`과 menu bar의 **Behavior Tuning…** 창은 MVP 0/0.5의 체감 검증 값만
노출한다. walk speed, idle pause, 다른 display 방문 확률, notice/catch thresholds,
접근 반응 창과 hit region, 휴식 진입 대기 시간이 실행 중 반영된다. macOS는 `UserDefaults`,
Windows는 `settings.rs`의 사용자 설정 파일에 저장한다. 접근 반경·속도·반응 시간
(`ApproachDistance` · `ApproachSpeed` · `ApproachHold`)은 직접 클릭 허용 조건이 아니다.
설정 키의 정본은 `tuning.rs::RuntimeTuningKey`이고, **저장되는 이름**은 같은 파일의
`storage_name`이 갖는다 — 셋은 `catchArmDistance` 등 옛 이름 그대로다(2026-09-18 리팩터,
`docs/maintenance-review.md`).

FatMochi의 idle frame을 visual identity의 기준으로 둔다. walk와 caught intro는 frame마다
alpha silhouette을 독립적으로 중앙 정렬하고, 크기는 idle bounding box에서 2px 이상
벗어나지 않는다. walk 첫 frame은 idle과 동일하고 나머지도 승인된 idle face pixel 및
볼보다 좁은 목·어깨 run을 유지한다. renderer가 world position을 이동시키므로 alpha bounds
center는 2px 이상 좌우로 움직이지 않아야 한다. 이 invariant는 asset test로 고정해
moonwalk, 목이 사라지는 체형 변화, 얼굴 drift regression을 함께 막는다.

caught track은 idle과 동일한 첫 frame에서 작은 앞발이 나타나는 짧은 non-loop intro이고,
dragged track은 그 마지막 자세와 이어지는 별도의 loop다. runtime은 mouseDown 시 intro
길이만큼 caught를 유지한 다음, pointer가 이미 이동 중이어도 dragged loop로 넘긴다. 실제
drag는 mouseUp까지 loop를 반복한다. 이동 없는 click은 panel ownership을 즉시 반납하고
같은 intro와 loop를 한 번 재생한 뒤 dropped로 전환하므로 underlying app을 추가로 막지
않는다. dragged frame은 이전의 배가 보이는 caught body를 복원한 180×183 bounds 안에서
짧은 팔다리만 움직이며, 앞·뒤의 대각선 발 쌍을 빠르게 교대한다. caught intro 32–35는
dragged asset을 수정해도 별도 track으로 그대로 유지한다.

현재 FatMochi authored atlas는 독립 effect layer를 쓰지 않으므로 각 frame의 visible alpha는
하나의 8-connected component여야 한다. asset test가 detached pixels와 다른 cell에서 잘려
들어온 debris를 검사한다. 향후 sparkle/Z 같은 분리 effect가 필요하면 pet body atlas에
섞지 않고 renderer effect layer로 추가한다.

## Safe-zone design

### BasicSafeZoneProvider

MVP 0.7 구현은 권한 없이 screen `visibleFrame`, Dock/menu-bar exclusion, edge/corner
preference, current-display stability, pointer distance, travel distance를 쓴다. 네 corner
region을 만들고 Dock이 차지한 left/right/bottom inset을 감지하면 인접 후보에 작은 bonus를
준다. 최종 center는 pet size를 반영해 visible frame 안으로 clamp한다.

`BasicSafeZoneProvider`(`RoamlingEngine`)는 snapshot을 이 pure planner에 전달하는 얇은
adapter다. 계산에 OS가 들어가지 않으므로 macOS 전용이 아니고, W1에서 `RoamlingMac` 밖으로
옮겼다.
MVP 3에서 Accessibility가 생기면 focused window/element, control/caret bounds를 obstacle로
추가하되 현재 fallback path를 유지한다.

### MVP 1 coarse work placement

`MacWindowProvider`는 `CGWindowListCopyWindowInfo`에서 frontmost process의 layer-0 bounds만
가져오며 window title과 contents는 버린다. `BasicInterestPositionPlanner`는 그 bounds의
아래쪽 좌우, 가능하면 window 바깥을 후보로 만들고 pointer distance, travel distance,
visible-frame clamp를 점수화한다. confidence는 0.55로 낮게 두며 bounds를 얻지 못하면 현재
위치에서 반응한다. 이 단계는 caret-aware placement를 흉내 내지 않는다.

pointer evade/catch/drag가 travel보다 우선한다. evade가 끝난 뒤 동일 destination을 다시
계산해 이어가며, sleep 중 event는 `wake -> stretch`가 끝날 때까지 pending했다가 이동한다.
이 규칙으로 agent event가 기존 creature interaction을 빼앗지 않는다.

### VisualSafeZoneProvider

Screen Recording opt-in일 때만 single snapshot을 downsample하여 edge density, local
variance, temporal stability를 점수화한다. OCR/LLM/network/disk write는 없다.

```text
CandidateScore =
  visualEmpty + caretDistance + controlDistance + edgePreference
  + stability + contextPreference + petComfort
  - pointerProximity - obstructionPenalty
```

confidence가 낮으면 중앙 후보를 만들지 않고 window/display corner로 fallback한다.
caret은 관심 위치지만 avoid radius 안에서는 강한 obstacle이다. minor caret movement는
head/look pose로만 반응하고 dwell/hysteresis가 지나야 위치를 바꾼다.

이 절은 후보를 **어떻게 점수화하는지**를 다룬다. 그 점수를 언제 다시 묻고, 언제 자리를
지키고, 언제 옮기는지 — 즉 결정의 흐름은 `docs/placement.md`에 있다. MVP 4에서 나온
배치 결함이 전부 점수가 아니라 그 흐름에 있었으므로, 배치 동작을 고치기 전에 그 문서를
먼저 읽는다.

## Permission model

| permission | 기능 |
| --- | --- |
| 없음 | render, wander, multi-monitor, pointer evade/catch/drag, basic sleep |
| Accessibility | focused app/window/element, caret hint, smarter basic placement |
| Screen Recording | opt-in visual empty-region placement |

MVP 0/0.5와 MVP 0.7은 추가 permission을 요청하지 않는다. `MacUserIdleProvider`는 event
tap이나 input 내용을 수집하지 않고 마지막 local input 이후 경과 시간만 조회한다.
후속 permission prompt는 사용자가 해당 기능을 켠 순간에만 설명과 함께 제시한다.

## Performance model

- active movement/evade/travel: 약 60 Hz, caught/drop: 약 30 Hz
- 접근 반응이 유지되는 짧은 구간(`approach_hold_until`): 60 Hz input gate
- idle: 12 Hz, look: 16 Hz (`PetRuntime::preferred_tick_interval`)
- sleep: 2 Hz (wake input은 최대 약 0.5초 안에 감지)
- display/AX/window tree: notification/debounce 기반
- screen capture: 활동 창 3초·배회/휴식 6초 간격의 단발 요청; 실패 시한·캐시는 `docs/capture.md`
- image atlas는 한 번 decode하고 frame crop을 cache

renderer는 event source를 모르고 `frame, position, direction, scale, visibility`만 받는다.
occlusion/static 상태에서 redraw를 중단할 수 있게 animation clock과 world clock을 분리한다.

## Decisions

### Native AppKit overlay

**Options:** Electron full-screen overlay, Tauri WebView, AppKit small panel.

**Chosen:** AppKit small panel. macOS의 Spaces/fullscreen/input semantics를 직접 제어하고
상주 비용을 줄일 수 있다. settings에는 SwiftUI를 나중에 섞을 수 있다.

### Shared Rust core (2026-09-02 결정)

**Options:** Rust core + FFI 선행, Swift pure module, app code에 직접 구현.

**Chosen:** Rust core와 플랫폼별 셸. 최초 Swift pure module 선택은 포팅 대조군으로 남았고,
현재 동작은 공유 Rust 런타임에서 변경한다. 기존 differential fixture를 재생성해서 차이를
숨기지 않는다. 선택 비교와 측정 근거는 `docs/history/windows.md`의 언어 결정 절에 보존한다.

### SpriteKit versus AppKit drawing

**Options:** SpriteKit scene, Core Animation/AppKit view.

**Chosen for MVP:** 작은 AppKit view가 atlas frame을 draw한다. 한 sprite의 translation과
frame swap에 scene graph가 필요하지 않다. particle/effect가 복잡해질 때 SpriteKit을
재평가한다.

### Local packages before gallery API

**Options:** Petdex network catalog 내장, local discovery, asset fork.

**Chosen:** local discovery. existing CLI와 Codex가 설치한 package를 modification 없이
읽고, network/gallery는 별도 installer milestone로 둔다.

### Authored built-in mascots with pose-derived fallback

**Options:** gallery pet 번들, 빈 화면, generated key-pose sheets, code-drawn cat.

**Chosen:** 실제 96×104pt overlay에서 승인된 얼굴과 silhouette을 identity 기준으로 고정하고,
현재 gate에서 보이는 walk/idle/sleep/caught/stretch/landing을 built-in별 authored atlas로
제공한다. FatMochi는 MVP 0.7에서 먼저 교체했고 Mochi는 사용자 피드백에 따라 MVP 2 안에서
같은 capability surface로 교체했다. 고양이식 forward stretch를 사용하며 인간처럼 앞발을
드는 후보는 폐기했다. Mochi의 왼쪽 walk는 오른쪽 authored strip의 exact mirror이고 idle
몸체는 원본을 유지한 채 눈 영역만 blink한다. code-drawn cat과 four-pose derivation은 resource
failure 전용 fallback이다. 이 내부 atlas는 third-party asset license에 의존하지 않으며
Petdex loader는 사용자 package와 fixtures로 계속 검증한다.

## 플랫폼 seam — 데스크톱 두 구현과 Android A0–A3

**이 절은 한때 "Windows 쪽에서 채울 자리"였다. 2026-09-04에 W7까지 닫히면서 양 플랫폼이
같은 seam을 실제로 채웠고, 마지막 게이트 W8(지정 앱 source의 Windows 배선)도 2026-09-12에
닫혀 v0.5.0으로 나갔다.** 게이트는 전부 끝났다 — 지금 유효한 것은 `docs/windows.md`.

런타임이 기계에 닿는 통로는 `PlatformServices` 하나다. macOS 쪽 조립은
`MacPlatform.makeServices()`에, Windows 쪽은 `rust/roamling-win/src/platform.rs`에 모여
있다. **Win32 타입도 AppKit 타입도 그 파일을 넘지 않는다.**

```text
DisplayProviding        currentDisplaySet()
DisplayChangeObserving  observeDisplayChanges(_:)
WindowProviding         currentWindows(), currentActivityLocationHint()
PointerProviding        currentPointer(at:)
UserIdleProviding       idleDuration(at:)
FocusProviding          isAuthorized, requestAuthorization(), currentFocus()
SafeZoneProviding       safeZones(in:)          — BasicSafeZoneProvider가 이미 만족
CaptureProviding        isAuthorized, requestAuthorization(), captureLuminanceField(for:)
PetOverlayProviding     setPosition/setVisible/setInteractionEnabled/setScale/
                        setHitRegionScale/setFrameImage/containsPet + inputHandler
```

각 자리를 무엇으로 채웠는지. **오른쪽 열은 계획이 아니라 실물이다** — 몇 군데는 계획했던
API보다 싼 길이 실측으로 이겼고, 그 근거는 `docs/history/windows.md` 5절과 W5에 있다.

```text
DisplayProvider    NSScreen             -> EnumDisplayMonitors
WindowProvider     CGWindow/AX          -> HWND/Win32 (DWMWA_EXTENDED_FRAME_BOUNDS)
PointerProvider    NSEvent              -> GetCursorPos
UserIdleProvider   CGEventSource        -> GetLastInputInfo
FocusProvider      AXUIElement          -> GetGUIThreadInfo  (UI Automation이 아니다)
SafeZoneProvider   visibleFrame         -> MONITORINFO.rcWork
OverlayProvider    NSPanel              -> layered click-through window
CaptureProvider    ScreenCaptureKit     -> Desktop Duplication  (BitBlt·WGC 둘 다 아니다)
```

**권한 모델은 여기서 갈린다.** Windows는 캡처에 프롬프트가 없어서 "OS 승인이 곧 동의"가
성립하지 않는다 — 그쪽 캡처는 opt-in 설정 뒤에 둔다. `docs/windows.md`의 권한 모델 절.

Game/media도 동일하다. official telemetry/local event를 먼저 쓰며 occasional visual
detection은 opt-in fallback이다. injection, process memory, anti-cheat-sensitive hook은
Roamling의 관찰자 모델과 맞지 않아 금지한다. 붙일 때의 상태 낱말은
`docs/state-sources.md`가 이미 자리를 잡아 뒀다.

**Android 셸은 2026-09-20에 비공개 저장소로 옮겼다(`docs/android.md`).** 아래는 옮기던 날의 모습이고,
이 저장소에는 더 이상 그 파일들이 없다. 코어가 세 번째 플랫폼에 어떻게 닿는지의 기록으로 남긴다.

Android A0는 `CoreSmokeActivity.kt`
의 단발성 호출이다. `MainActivity`가 권한을 받고 `MochiOverlay`로 미리보기를 띄우며,
A2 `PreviewRuntime`이 공유 `PetLoop`의 걷기·휴식·터치를 연결한다. A3부터 창과 이미지는
`CompanionService`가 소유하며 Activity는 LocalBinder로 상태와 제어만 연결한다.
아래 Android 열은 옮기던 날의 코드를 적은 것이다.

| 자리 | macOS | Windows | Android A0–A3 |
|---|---|---|---|
| display | `NSScreen` | `EnumDisplayMonitors` | `currentWindowMetrics`에서 system bar·cutout insets를 뺀 경계 |
| displayChanges | 화면 변경 구독 | 메시지 루프 | Service.onConfigurationChanged에서 dp 위치 운반·창·insets 재계산 |
| safeZone | visible frame | `rcWork` | 별도 목록 없음 — display에 insets 적용 |
| pointer | `NSEvent` | `GetCursorPos` | `MotionEvent` raw 좌표/density, 직접 `touch_down` 뒤 공유 drag/up, 손가락 없으면 화면 밖 |
| userIdle | `CGEventSource` | `GetLastInputInfo` | 실제 overlay/outside/Activity 터치 이후 단조 시계 경과 |
| focus | AX | `GetGUIThreadInfo` | 권한 false, 쿼리 없음 |
| capture | ScreenCaptureKit | Desktop Duplication | 권한 false, 휘도 없음 |
| window | CGWindow/AX | HWND/Win32 | 없음 |
| overlay | NSPanel | layered window | `TYPE_APPLICATION_OVERLAY`, 96×104 dp 터치 영역, 서비스 소유. 숨김·잠금 시 창·틱 제거 |
| images | AppKit bitmap | DIB | A1 `MascotAtlas`의 premultiplied RGBA8 → `ARGB_8888` bitmap |
| coordinateSpace | world 변환 | DPI로 나눔 | px ÷ density, y 아래 방향 |

Kotlin → JNA → `libroamling_android.so` 안의 UniFFI → 기존 `PetLoop` 순서다.
진입점 크레이트의 `default_tuning`은 코어 기본값을 내보내며 행동을 복제하지 않는다.
A1의 `MascotAtlas`·`Player`도 같은 라이브러리의 UniFFI를 통해 기존 에셋과
`AnimationResolver`·`PetAnimationPlayer`를 호출한다. A2 `PreviewRuntime.tick`은 코어의 capability·
delta_time·locomotion_rate를 플레이어로 전달하고, `MochiOverlay.schedule`은 코어가 요청한 주기로
다음 틱을 예약한다. 직접 터치의 진입점 `PetRuntime::touch_down`은 데스크톱 `pointer_down`과
같은 catch 본체를 사용한다. A3 `CompanionService.reconcileVisibility`는 사용자의 수동 숨김과
화면/잠금 상태를 따로 확인하며, `MochiOverlay.pause`는 코어 hidden·접촉 해제와 콜백 제거를
묶는다. 서비스는 조용한 알림의 재개/종료 제어를 유지하고, 명시적 종료 뒤 자동 재시작하지 않는다.
