# 릴리스 — 서명, 패키징, 배포 (macOS)

`CLAUDE.md`에는 규칙만 있고 절차는 여기 있다. **dmg 배치나 서명을 손대기 전에 이 문서를
읽는다** — dmg에서 원인을 세 번 잘못 짚었고, `.p12` 형식을 "개선"했다가 릴리스가 한 번 멈췄다.

Windows 쪽(설치 경로 · 업데이트 피드 · 릴리스가 맞춰야 하는 세 버전)은 `docs/windows.md`.

주요 조작·기능이 바뀌면 배포 전에 [사용 안내 절차](usage-guide.md)의 안내 revision과 한영 문구도
함께 갱신한다. 오류·성능 수정만 있는 릴리스는 안내 revision을 올리지 않는다.
`ROAMLING_SMOKE_TEST=1`에서는 안내를 표시하거나 읽음 상태를 저장하지 않는다.

## 빌드와 서명

```sh
./scripts/build-app.sh release   # build/Roamling.app
```

`build-app.sh`는 시작할 때 git-ignore된 `scripts/signing.env`가 있으면 source한다. 거기에
`ROAMLING_CODESIGN_IDENTITY`를 넣어 두면 매번 환경변수를 지정하지 않아도 된다. 설정 방법은
저장소의 `scripts/signing.env.example`에 있다. **identity 이름은 머신의 keychain에
종속되므로 script에 하드코딩하지 않는다** — 기여자의 빌드가 그 이름을 찾지 못해 실패한다.

**`build-app.sh`는 identity 없이는 빌드를 거부한다**(`ROAMLING_ALLOW_ADHOC=1`로만 우회).
ad-hoc이면 designated requirement가 cdhash로 고정돼 빌드할 때마다 macOS가 다른 앱으로 보고
Accessibility 권한이 사라진다.

## 자체 서명 인증서 (2026-09-04)

접근성·화면기록이 조용히 날아간다.

**`.p12`는 키체인 접근이 내보낸 그대로 쓴다 — 다시 감싸지 않는다.** macos-14에서 재보니
OpenSSL이 쓸 수 있는 형식 중 **`-legacy`만 `security import`가 받는다**(기본값도, AES +
SHA-1 MAC도 거부된다). 그 legacy가 곧 키체인이 쓰는 형식이다. RC2-40이 약하다는 지적은
맞지만 **답은 긴 암호지 다른 컨테이너가 아니다** — 바꿨다가 v0.3.0의 macOS 잡이
`MAC verification failed`로 멈췄고, 그때 `openssl`은 같은 암호로 파일을 잘 열었다.
`security`만 못 읽은 것이다.

`.github/workflows/check-macos.yml`이 **릴리스 없이** 이것을 시험한다
(`gh workflow run check-macos.yml`). **서명·dmg·패키징 파일을 건드린 푸시에서는 자동으로도
돈다** — 사람이 잊는 순간이 거기라서다. 평소 푸시에는 안 돈다. 인증서만이 아니라 **macOS 잡 전부**다 — 툴체인 · 인증서 ·
테스트 · 빌드 · 패키징 · dmg 왕복 · 실제 실행까지, 발행 직전에서 멈춘다. 릴리스가 쓰는 것과
같은 composite action(`.github/actions/signing-identity` · `swift-toolchain`)을 쓰므로 둘이
다르게 판정할 수 없다.

**인증서는 서명을 해 봐서 판정한다.** `security find-identity -v`를 보면 안 된다 — 그건
*신뢰*를 거르고, 자체 서명 인증서는 새 러너에서 신뢰되지 않아 멀쩡한 인증서를 두고
`0 valid identities found`라고 한다. codesign은 서명에 신뢰가 필요 없고 검증에만 필요하다.

`.p12`와 암호는 GitHub Secret(`MACOS_CERT_P12` · `MACOS_CERT_PASSWORD`)에 있고
`.github/workflows/release.yml`의 macOS 잡이 임시 키체인에 넣어 서명한다. **`build-app.sh`는
이제 identity 없이는 빌드를 거부한다**(`ROAMLING_ALLOW_ADHOC=1`로만 우회).

배포물은 둘이다 — 사람이 받는 `.dmg`(Applications 심볼릭 링크로 드래그드롭), 업데이터가
받는 `.zip`.

## dmg 창은 커밋된 두 파일이다

`assets/dmg-background.png`와 `assets/dmg/DS_Store`. `scripts/build-dmg-background.sh`가
둘을 만들고(uv 필요), `build-dmg.sh`는 복사만 한다. 아이콘을 커밋하는 것과 같은 이유다 —
릴리스가 그리지도 스크립트하지도 않는다.

**`.DS_Store`를 Finder로 만들지 않는다.** 볼륨을 열어 손으로 정렬시키는 것이 보통인데 그건
데스크탑 세션과 자동화 권한이 필요하고, 릴리스 러너에도 이 환경에도 없다 — `-1712`
(AppleEvent 시간 초과)로 실패하고 껍데기만 남긴다. dmgbuild가 하는 대로 직접 쓴다.

배치를 고칠 때 필요한 것 넷. 전부 실측이고, 모르면 원인을 엉뚱한 데서 찾게 된다:

- **`WindowBounds`는 내용이 아니라 창 전체다.** Finder가 제목표시줄 27포인트를 먼저 떼고,
  경로 막대를 켠 사람에게서 32를 더 뗀다. 400을 달라고 하면 341이 남는다.
- **경로 막대·상태 막대는 Finder 전역 설정이라 dmg가 끌 수 없다.** `bwsp`에 `ShowPathbar:
  False`를 적어도 켜 둔 사람에게는 나온다. 그래서 **그림의 아래쪽은 여백으로 비운다** —
  잘려도 되는 것만 잘리게. 지금 배치는 창 프레임 428, 내용은 위 340 안에 있다.
- **배경은 왼쪽 위 기준으로 1픽셀 = 1포인트, 확대·축소가 없다.** 그림 크기가 곧 배치다.
- **hidpi 2페이지 TIFF는 쓰지 않는다.** `tiffutil -cathidpicheck`이 규격대로 만들어도
  (640×400 @72dpi + 1280×800 @144dpi) Finder가 짝으로 읽지 않는다. 단일 해상도 PNG를 쓴다.

**증상을 눈대중으로 재지 않는다.** 여기서 원인을 세 번 잘못 짚었다. 좌표와 격자를 그린
배경으로 dmg를 만들어 한 번 열어 보면 배율·기준점·실제 내용 높이가 한눈에 나온다.

`assets/dmg/render-dmg-background.swift`와 `assets/dmg/write-ds-store.py`는 **같은 좌표를
따로 들고 있다.** 한쪽만 고치면 화살표가 빈 곳을 가리킨다.

볼륨 이름에 버전을 넣지 않는다. 배경은 별칭으로 참조되고 별칭은 만들어진 경로를 기억하므로,
릴리스마다 바뀌는 이름은 아무도 가진 적 없는 볼륨을 가리키게 된다.

**Intel Mac은 지원하지 않기로 했다 (2026-09-04).** arm64만 빌드한다. 덮으려면 universal
빌드가 필요한데 — Rust 두 타깃 · Swift 두 슬라이스 · `lipo` — Apple이 2023년에 판매를
끝낸 기계를 위한 값이다. Intel Mac은 피드에 항목이 없어 **"최신"이라는 답을 받고**, 실행
못 할 것을 받지는 않는다. 되돌리려면 `build-rust-core.sh`와 `build-app.sh` 양쪽에 타깃을
추가하고 워크플로의 appcast 줄에 `macos-x86_64`를 더한다.

Apple Developer Program 연 $99는 **여전히 안 냈다.** 내면 첫 다운로드 마찰이 사라진다.

## 0.7.1 배포 결과 (2026-10-05)

- 릴리스 커밋 `a0796d3`, 태그 `v0.7.1`. Windows·macOS·공유 코어 버전 0.7.1로 통일.
- https://github.com/creatorKoo/Roamling/releases/tag/v0.7.1 에 정식 공개 완료.
- Release 워크플로 `37259297845` 및 메인 Windows/macOS 검사 모두 성공.
- 공개 파일 6개를 인증 없이 다운로드해 GitHub 자산 SHA-256과 대조했다.
- `releases/latest/download/appcast.json`은 0.7.1이며 태그 피드와 동일하다.
- `roamling-appcast verify`로 피드·Windows 실행 파일·macOS ZIP의 Ed25519 서명 검증 통과.
- Windows PE와 macOS Info.plist의 제품/빌드 버전 0.7.1 확인. macOS 서명·패키지 실제 실행은 CI에서 확인.
- Android도 0.7.1/7001, 같은 코어 커밋으로 서명 번들·로컬 검사·원격 CI를 완료했다.
  Android 자료는 비공개 저장소에 유지한다. Play Console 브라우저 연결이 없어 내부 테스트 업로드는 미완료다.

## 0.7.2 배포 결과 (2026-11-30)

- 릴리스 커밋 `2fc3459`, 태그 `v0.7.2`. 담긴 것은 R31(`docs/requests.md`) — 몸 크기에 맞춘 걷는 속도, 누룽 쌀 새 색, 그리고
  Android만 켜는 폰 성향.
- https://github.com/creatorKoo/Roamling/releases/tag/v0.7.2 에 공개. 자동으로 생긴 본문이 변경 비교 링크 한 줄뿐이라, 앱의 업데이트
  안내가 여는 그 페이지에 데스크톱에서 달라진 두 가지(걷는 속도, 누룽 쌀 — 이미 고른 사람은 다시 골라야 새 색)를 적었다.
- Release 워크플로 `46418701900`과 main의 Check Windows `46418695756` · Check macOS `46418695674` 모두 성공. macOS 작업은 패키징된
  앱을 실제로 켜 보는 `smoke-launch`를 지났다.
- 공개 파일 6개를 로그인 없이 받아 GitHub 자산의 SHA-256과 대조했다 — 모두 같다.
- `releases/latest/download/appcast.json`은 0.7.2이고, 피드와 서명 파일이 태그의 것과 바이트까지 같다.
- `roamling-appcast verify`(앱에 든 공개키)로 피드·Windows 실행 파일·macOS ZIP의 Ed25519 서명 통과.
- 받은 `roamling.exe`의 제품·파일 버전, `Roamling-Setup.exe`의 제품 버전, ZIP 속 `Info.plist`의 두 버전 모두 0.7.2.
- Android는 같은 코어 커밋을 고정해 0.7.2/7002로 올렸다(비공개 저장소). 서명 번들과 Play 업로드는 사용자가 한다.

## 0.7.3 배포 결과 (2026-12-28)

- 릴리스 커밋 `d0ff3db`, 태그 `v0.7.3`. 담긴 것은 보리 새 그림(R34), 결함 묶음(B13), Windows에서 영상 비키기(R35·R36). 사용 안내 revision 4.
- https://github.com/creatorKoo/Roamling/releases/tag/v0.7.3 에 공개하고 본문에 달라진 점을 적었다.
- main의 Check Windows `52213186239` · Check macOS `52213186118`이 통과한 뒤 태그를 밀었다. Release 워크플로 `52214447717`은 두 번째에
  성공했다 — 첫 번째는 GitHub에 남는 맥 러너가 없어 macOS 작업이 15분 기다리다 시작도 못 하고 취소됐다. `gh run rerun --failed`로 그
  작업만 다시 돌렸다.
- 공개 파일 6개를 로그인 없이 받아 GitHub 자산의 SHA-256과 대조했고, `latest`의 피드와 서명이 태그의 것과 바이트까지 같다.
- `roamling-appcast verify`(앱에 든 공개키)로 피드·Windows 실행 파일·macOS ZIP의 Ed25519 서명 통과.
- `roamling.exe`의 제품·파일 버전, `Roamling-Setup.exe`의 제품 버전, ZIP 속 `Info.plist`의 두 버전 모두 0.7.3.
- Android는 올리지 않았다.

## 0.7.4 배포 결과 (2026-12-28)

- 릴리스 커밋 `56bf42c`, 태그 `v0.7.4`. 담긴 것은 휙 던지기(R37)와 제미나이 창 목록(B14). 사용 안내 revision 5.
- https://github.com/creatorKoo/Roamling/releases/tag/v0.7.4 에 공개하고 본문에 달라진 점을 적었다.
- main의 Check Windows `52225298445` · Check macOS `52225298438`(204개 통과)이 끝난 뒤 태그를 밀었다. macOS 검사는 두 번째에 돌았다 — 첫
  번째는 0.7.3 때처럼 남는 맥 러너가 없어 15분 기다리다 시작도 못 하고 취소됐다. Release 워크플로 `52228694457`은 한 번에 성공했다.
- 공개 파일 6개를 로그인 없이 받아 GitHub 자산의 SHA-256과 대조했고, `latest`의 피드와 서명이 태그의 것과 바이트까지 같다.
- `roamling-appcast verify`(앱에 든 공개키)로 피드·Windows 실행 파일·macOS ZIP의 Ed25519 서명 통과.
- `roamling.exe`의 제품·파일 버전, `Roamling-Setup.exe`의 제품 버전, ZIP 속 `Info.plist`의 두 버전 모두 0.7.4.
- Android는 올리지 않았다.
