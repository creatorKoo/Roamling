# Mochi 시트 — 지금 무엇이 그려져 있는가

**as-built.** 이 문서는 현재 시트의 사실만 적는다.

**2026-12-22부터 시트는 `draw_mochi.py`가 도형 좌표로 그린 것이다 (R34).** 그 스크립트는 **공개하지 않는다** — 보리 그림은
공개물이 아닌데(`ARTWORK.md`) 스크립트가 있으면 전부 그려진다. 비공개 Android 저장소의 `scripts/`에 있다. 그림을 고칠 때는
그 파일의 숫자를 바꿔 다시 그린다 — 시트의 픽셀을 손대지 않는다. 자세·머리 높이·기울기는 그 전
시트(`mochi-v3`)를 칸마다 재서 옮긴 것이라, v3를 왜 그렇게 만들었는지의 진단·계획·행별 목표
(`docs/history/mochi-v3-plan.md`)와 아래 "계획과 갈린 곳"은 **자세에 관해서는** 지금도 유효하다.

어휘는 `docs/state-contract.md`에서 고정됐고, 각 행이 언제·얼마나 오래 떠 있는지는
`docs/behavior-flow.md`에 있다. 아트 불변식은 `docs/art/mochi-animation-handoff.md`.

## 완료 — 실제로 만들어진 것

**2026-12-22 사용자가 88칸 전부를 승인했고(원문은 `docs/requests.md` R34) 빌드에 들어가 있다.** 같은 날 `stretching`을
14칸으로 다시 그리고 `sleeping`의 웅크린 몸을 80%로 줄였다("잠자기 보리 몸이 너무 커") — 이 둘도 승인됐다.

QA 게이트는 표준 57칸·확장 37칸 **0실패**로 통과한다. 중심 허용치는 넓혀서 잰다 — 이 시트는 테두리
상자가 아니라 **머리와 무게중심**을 맞췄다. 달리기의 무게중심은 한 걸음에 10px 움직이고(v3는 16px)
테두리 상자의 가운데는 23px 움직인다(v3는 1px).

```sh
uv run --with pillow --with numpy python ../Roamling-android/scripts/draw_mochi.py --out output/mochi-v4
uv run --with pillow --with numpy python scripts/pet_qa.py output/mochi-v4/standard.png --baseline 175 \
    --center-tolerance 99 --row-center-tolerance 99 --allow-airborne r1c0 --allow-airborne r1c1 \
    --allow-airborne r1c4 --allow-airborne r2c0 --allow-airborne r2c1 --allow-airborne r2c4 --allow-airborne r4c2
uv run --with pillow --with numpy python scripts/pet_qa.py output/mochi-v4/extension.png --rows 5 --baseline 175 \
    --center-tolerance 99 --row-center-tolerance 99
```

통과한 두 PNG를 무손실 WebP로 바꿔 `BuiltInPets/`에 넣고, 풀어서 픽셀이 같은지 본다. 색칠은 눈을 잉크
고리로 찾으므로(`docs/palette.md`) **그림을 고치면 색을 입힌 시트에서 눈도 다시 본다** — 뺨에 댄 앞발의
검은 호 한 쌍이 감은 눈으로 잡힌 적이 있다.

### 시트

| | 파일 | 격자 | 픽셀 | 그려진 칸 |
|---|---|---|---|---|
| 표준 | `spritesheet.webp` | 8×9 | 1536×1872 | 57 / 72 |
| 확장 | `roamling.webp` | 8×5 | 1536×1040 | 37 / 40 |

셀은 192×208, 지면선은 모든 행에서 175다. 확장 인덱스는 패키지 격자 끝에서 이어지므로
72번이 확장 시트의 첫 칸이다. 확장 시트의 빈 칸은 79 · 110 · 111 셋이다.

앱이 쓰는 것은 `Sources/RoamlingPet/Resources/BuiltInPets/`(내장)이다. **설치된
`~/.codex/pets/mochi-v3/`는 옛 그림 그대로다** — 아직 새 시트로 패키지를 만들지 않았다.

### 트랙

`인덱스`는 그려진 칸, `길이`는 실제 재생 길이다. 매니페스트와 `MascotPetFactory`가 같은
값을 들고 있고 테스트가 그걸 고정한다.

| 트랙 | 시트 | 인덱스 | 프레임 | 길이 | loop |
|---|---|---|---|---|---|
| `idle` | 표준 | 0–5 | 6 (트랙 17) | 1.70s | ○ |
| `running-right` | 표준 | 8–15 | 8 | 1.06s | ○ |
| `running-left` | 표준 | 16–23 | 8 | 1.06s | ○ |
| `waving` | 표준 | 24–27 | 4 | 0.70s | ✕ — 9행 계약을 채우는 짧은 만세. 앱은 `celebrate`를 튼다 |
| `jumping` | 표준 | 32–36 | 5 | 0.84s | ✕ |
| `failed` | 표준 | 40–47 | 8 (트랙 10) | 1.22s | ✕ |
| `waiting` | 표준 | 48–53 | 6 | 1.01s | ○ |
| `running` | 표준 | 56–61 | 6 | 0.82s | ○ |
| `review` | 표준 | 64–69 | 6 | 1.03s | ✕ |
| `gaze` | 표준 | 64–69 | 6 | 1.03s | ○ |
| `sleeping` | 확장 | 72–74 | 3 | 2.00s | ○ |
| `caught` | 확장 | 75–78 | 4 | 0.60s | ○ |
| `sitting` | 확장 | 80–83 | 4 | 2.40s | ✕ |
| `stretching` | 확장 | 88–95, 104–109 | 14 (트랙 15) | 2.60s (칸마다 다름 — 가장 늘어난 f6 · f7에서 0.68) | ✕ — 마지막 칸은 `idle`의 0번이다 |
| `celebrate` | 확장 | 96–103 | 8 (트랙 10) | 1.20s | ✕ — 두 발을 들고 100·101을 두 번 오간다 |
| `greeting` | 확장 | 84–87 | 4 (트랙 11) | 1.20s | ✕ — 한 발을 들고 85·87을 오간다. 작별과 아침 인사 |

`idle`과 `failed`는 그려진 칸보다 트랙이 길다. `idle`은 0번 칸을 12번 반복해 1.2초를
정지로 채우고, `failed`는 40번으로 두 칸 더 돌아와 끝을 중립에서 멈춘다.

### 계획과 갈린 곳 (v3)

행별 근거는 전부 `output/v3/approvals.json`의 `notes`에 있다. 아래는 무엇이 갈렸는가만
적는다 — **왜 갈렸는지는 그 파일이 정본이고, 여기 요약을 근거로 삼지 않는다.**

| | 2절 계획 | 실제 | 갈린 이유 |
|---|---|---|---|
| `gaze` | 확장 시트에 2칸 신규 | **표준 `review` 행을 다시 타이밍**해 빌린다. 새 칸 0 | 전용 행을 네 번 시도했지만 귀가 길어지며 고양이가 12~16px 커져 "긴장한 고양이"가 아니라 "큰 고양이"가 됐고 수염 수가 안 잡혔다. 대신 커서 거리가 재생 속도를 몬다 — 인지 범위 끝에서 느리고 잡히는 거리에서 두 배. 반려 후보는 `output/v3/bcuts/gaze-ears-perked` |
| `sleeping` | 4프레임 | 3프레임 | 생성된 네 번째 칸이 면적 11%·높이 4px 커서 등이 부푸는 게 아니라 고양이 전체가 부풀었다. 몇 분씩 도는 루프라 버렸다 |
| `sitting` | 2프레임 | 4프레임 | 꾸벅 한 번을 네 칸으로 — 눈 반쯤 감김 · 거의 감김 · 턱 떨굼 · 화들짝 |
| `caught` | 2프레임 | 4프레임 | |
| `stretching` | 계획에 없음 | **8프레임 신규**, 2026-12-22에 14프레임 | `sleeping`이 들어오자 웅크린 자세에서 앉은 자세로 튀는 구간이 생겼다. 양 끝이 이웃 행과 맞아야 하는 유일한 행. 여덟 칸에서는 웅크린 채 눈만 번쩍 떴고, 꼬리와 엉덩이가 한 칸에 치솟았고, 선 칸에서 앉은 칸으로 윤곽의 36%가 한 번에 바뀌었다 |
| 확장 격자 | 8×2 | 8×3 | 위 프레임 수의 결과 |
| `pet.json` | `animations` 제거 | **남겼다** | `idle` 1.70초는 0번 칸을 12번 반복해야 나오는 길이라 프레임 목록 없이는 표현되지 않는다. 나머지 여덟은 표준 길이라 값이 같다 |

**확장 행은 프레임 수가 고정이 아니다.** Petdex 아홉 행은 렌더러가 앞 N칸만 읽으므로 수가
계약이지만(0절), 확장 행은 Roamling과 Codex만 읽으므로 3칸이든 8칸이든 된다.
