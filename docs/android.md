# Android — 비공개 저장소로 옮겼다 (2026-09-20)

**Android 앱은 이 저장소에 없다.** 2026-09-20에 비공개 저장소로 옮겼고, 그 앱은 공개하지 않는다
(사용자 결정, `docs/requests.md` R23). 이 파일은 그 사실과, **이 공개 저장소에서 무엇이 Android에 닿는지**를
적는 자리로 남긴다 — 다른 문서의 옛 링크도 여기로 온다.

## 옮겨 간 것과 남은 것

- 옮겨 갔다: `android/`(Gradle 프로젝트), `rust/roamling-android/`(UniFFI 진입점 크레이트),
  `scripts/build-android-core.*` · `scripts/test-android*.ps1`, `check-android` 워크플로, 그리고 이 파일에
  있던 설계·게이트·실측 기록 전부.
- 옮기기 전의 모습은 이 저장소의 이력에 그대로 있다 — 마지막은 `a61fccd`(v0.6.8)이다. 이력은 다시 쓰지
  않았고, 거기까지 공개된 것은 공개된 조건 그대로 남는다.
- **남았다:** 코어 그 자체. Android 앱은 이 저장소를 서브모듈로 고정해 `rust/roamling-core`와
  `rust/roamling-pet`을 그대로 빌드한다. 그래서 아래 둘은 Android 전용처럼 보여도 코어의 일부라 여기 있다.
  - `rust/roamling-core/uniffi.toml` — Kotlin 바인딩 설정(`android = true`, `Pointer` 이름 바꿈).
  - `rust/.cargo/config.toml`의 `*-linux-android` 링커 플래그(16 KB 페이지).

## 쓰다듬기 이펙트 코어 추가 (2026-09-22, R25)

`PetLoop.effect_frames()`와 `FfiEffectFrame`을 추가했다. 폴리곤 좌표는 펫 중심 기준,
펫 너비 단위이며 y는 아래 방향이다. RGB와 투명도를 함께 전달한다.
기존 tick 입력·출력 레코드 필드는 바꾸지 않았다. Android 앱의 고정 코어 버전과 셸은
이번 작업에서 갱신하지 않았다. 후속 통합에서 바인딩을 재생성하고 입력 통과 레이어와
길게 누르기 제스처를 함께 검증해야 한다. 설계는 [이펙트 문서](pet-effects-design.md).

## 폰 성향과 크기에 맞춘 걷는 속도 (2026-11-29, R31)

`handheld_tuning()`(걷기 사이 멈춤 15)과 `PetLoop.set_handheld(bool)`을 추가했다 — 둘 다 추가뿐이고 기존
레코드·메서드는 그대로다. 펫이 무엇을 하는지는 `docs/behavior-flow.md` 3.2. 걷는 속도가 몸 크기를 따르는 것은
셸이 할 일 없이 모든 셸에 온다(이미 넘기는 `set_object_size`·`set_scale`을 쓴다). Android 셸이 새 둘을 부르려면
비공개 저장소에서 `core/`를 이 커밋으로 옮겨 바인딩을 다시 만든다.

## 음악에 고개 까딱 코어 입구 추가 (2026-12-28, R38)

`PetLoop.note_media(is_playing: bool, is_watched: bool)`을 추가했다 — 추가뿐이고 기존 레코드·메서드는 그대로다.
새로 붙은 capability(`Greet` · `Thrown` · `ThrownLeft` · `Dizzy` · `Nod`, `PET_CAPABILITIES` 인덱스 16–20)와
`set_celebrate_track` · `set_greet_track`도 함께 추가됐다. Android 셸은 `core/` 서브모듈을 올리고 바인딩을 재생성해
`AudioManager.registerAudioPlaybackCallback`에서 `note_media`를 넘긴다([`music.md`](music.md)).

## 이 저장소에서 일할 때 지킬 것

- **FFI 표면(`rust/roamling-core/src/ffi/`)은 Android와의 계약이다.** Swift만 보고 이름·인자·레코드를 바꾸면
  Android 쪽 Kotlin 바인딩이 같이 바뀐다. 이 저장소의 CI는 더 이상 그것을 잡지 못한다 — Check Android가
  같이 옮겨 갔다. FFI를 바꾼 릴리스는 Android 저장소에서 코어를 올려 빌드해 봐야 끝난 것이다.
- `PetLoop`가 셸에 요구하는 입력(`FfiTickInput`)과 그 뜻을 바꾸는 것도 같다. Android 셸은 포인터를 손가락이
  닿아 있을 때만 주고, 캡처·포커스 권한은 늘 false로 준다.
- 내장 보리 그림(`Sources/RoamlingPet/Resources/BuiltInPets/`)은 Android 앱에도 그대로 들어간다.
  그림의 조건은 `ARTWORK.md`.
- Android에 대한 요청은 이제 비공개 저장소의 문서에 적는다. 분리 전의 기록(R6 · R17 · R18 · R23)은
  `docs/requests.md`에 남아 있다.
