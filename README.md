# TrayPaws

> <a href="https://github.com/stchun"><img src="https://github.com/stchun.png?size=80" width="40" height="40" align="left" alt="stchun"></a>
> **아이디어 · 원본: [@stchun](https://github.com/stchun) 님의 [runcat_python](https://github.com/stchun/runcat_python)**<br>
> 이 프로젝트는 stchun 님이 만든 Python 버전에서 시작했습니다. 기능 구성과 구조를 원작자의 허락을 받아 옮겼습니다. 감사합니다!
>
> 이 프로젝트의 이름은 0.3.10 까지 "RunCat (Rust)" 였고, 0.4.0 부터 **TrayPaws** 입니다. 원조 [RunCat](https://kyome.io/runcat/index.html)(Takuto Nakamura 님)과는 관련이 없는 별개의 프로젝트입니다. 자세한 내용은 [출처](#출처)를 참고하세요.

[runcat_python](https://github.com/stchun/runcat_python)을 Rust로 포팅한 macOS 메뉴바 리소스 모니터입니다.
**Windows 11 트레이 버전**도 함께 제공합니다 (아래 [Windows](#windows) 참고).
강아지 아이콘이 CPU/GPU 부하에 따라 빨리 달리고, 메뉴를 열면 시스템 상태를 자세히 보여줍니다.

Python 버전과 기능은 같고, 런타임·인터프리터 없이 **단일 네이티브 바이너리**로 동작합니다.

## 기능 (원본과 동일)

| 항목 | 수집 방법 |
|---|---|
| CPU / Memory | `sysinfo` |
| GPU 사용률 (Device / Renderer / Tiler) | IOKit `AGXAccelerator` → `PerformanceStatistics` |
| CPU/GPU 다이 온도 | IOHIDEventSystem (private API, Apple Silicon) |
| 팬 RPM | AppleSMC `IOConnectCallStructMethod` (`FNum`, `F{i}Ac`, `F{i}Mx`) |
| Top CPU / Top MEM 3개 | `sysinfo` 프로세스 목록 |
| 디스크 | `statfs("/")` |
| 배터리 / 충전 와트 | `IOPSCopyPowerSourcesInfo`, `IOPSCopyExternalPowerAdapterDetails` |
| 네트워크 속도 | `getifaddrs` (AF_LINK `if_data`) |
| Ollama 모델 · VRAM · 컨텍스트 · GPU 오프로드 · 아키텍처 | `localhost:11434/api/ps`, `/api/show` |
| Ollama 프로세스 CPU/메모리 | 이름에 `ollama`가 들어간 프로세스 |
| Claude / Codex / Cursor 사용량 | 각 앱의 로그인 토큰으로 사용량 API 조회 (아래 참고) |

### AI 서비스 사용량 (Claude / OpenAI Codex / Cursor)

각 앱에 로그인해 두면 메뉴에 사용량이 자동으로 표시됩니다. 로그인하지 않은 서비스는 메뉴에서 숨겨집니다.

| 서비스 | 필요한 로그인 | 표시 내용 |
|---|---|---|
| Claude | Claude Code (`claude` → `/login`, Pro/Max 구독) | 5시간 · 주간(7d) · 주간 Opus/Sonnet 한도 사용률, 리셋까지 남은 시간 |
| Codex | Codex CLI (`codex login`, ChatGPT 계정) | 5시간 · 주간 한도 사용률, 리셋까지 남은 시간, 크레딧 |
| Cursor | Cursor 앱 로그인 | 이번 결제 주기 플랜 사용률, 사용 금액 / 한도, On-demand 사용액 |

- 5분마다 조회하고, 메뉴를 열었을 때 마지막 조회가 2분 이상 지났으면 즉시 다시 조회합니다. 화면이 꺼져 있으면 조회하지 않습니다.
- 잠자기에서 깨어나면 15초 뒤(네트워크 재연결 대기) 바로 다시 조회합니다. 그 전까지 리셋 시각이 지난 한도는 "리셋됨"으로 표시하고,
  조회에 실패해 이전 값을 보여 줄 때는 언제 받은 값인지("12분 전 값") 함께 표시합니다.
- 각 앱이 저장해 둔 로그인 토큰을 **읽기만** 하고 갱신하지 않습니다(갱신하면 원래 앱의 로그인이 끊길 수 있음).
  "토큰 만료"가 보이면 해당 앱(`claude`, `codex`, Cursor)을 한 번 실행하면 됩니다.
  - Claude Code 의 접근 토큰은 몇 시간마다 만료되고, `claude` 가 **요청을 보낼 때** 갱신합니다.
    세션을 열어 둔 채 오래 잠자기했다면 깨어난 뒤 `claude` 에서 한 번 입력하면 1분 안에 다시 표시됩니다.
  - 만료 상태에서는 1분마다 저장된 토큰만 다시 확인합니다 (서비스로 요청하지 않음).
  - 잠자기에서 깨어난 직후 네트워크가 아직 붙지 않았으면 30초 간격으로 다시 시도합니다.
- **Claude 사용량은 Claude Code 로그인으로 가져오며, 계정 단위 값입니다.**
  5시간 · 주간 한도는 Claude Code · Claude Desktop · claude.ai 웹이 함께 쓰므로,
  Claude Code 에 Desktop 과 **같은 계정**으로 로그인해 두면 Desktop · 웹에서 쓴 양도 함께 반영됩니다.
  표시되는 것은 기본 설정 폴더(`~/.claude`)로 `claude` 에 로그인한 **한 계정**입니다.
- **Claude Desktop 사용량 (선택 기능, 기본 꺼짐).**
  Claude Code 와 **다른 계정**을 Desktop 에서 쓰는 경우, 설정 → Claude Desktop 에서 켜면
  (메뉴 → 빠른 설정에서도 켤 수 있음) "Claude Desktop" 줄이 따로 추가됩니다. Desktop 이 저장해 둔 OAuth 토큰(범위가 제한된 사용량용 토큰)을
  **읽기만** 하고 갱신하지 않으며, Claude Code 와 같은 `api.anthropic.com` 으로만 보냅니다.
  Claude Code 와 같은 조직(계정)이면 같은 값이므로 "Claude" 줄만 보입니다 (두 토큰의 조직을 `api.anthropic.com` 프로필로 한 번 확인).
  macOS 에서는 처음 켤 때 macOS 가 키체인 **"Claude Safe Storage"** 접근을 묻습니다 (Desktop 이 로그인 정보를 암호화한 키).
  "항상 허용"을 누르세요. "거부"하면 24시간 동안(또는 TrayPaws 재시작 전까지) 다시 묻지 않고 이유를 표시합니다.
  5h(5시간) 한도는 Claude 가 해당 계정에 값을 줄 때만 표시됩니다. 플랜·계정에 따라 공식 사용량 페이지에도 5h 가 없으면
  7d 만 보이며, 이는 정상입니다.
- **Claude 첫 실행 시 macOS가 Keychain 접근 허용을 묻습니다** (`security`가 "Claude Code-credentials"에 접근).
  "항상 허용"을 누르세요. "거부"를 누르면 24시간 동안(또는 TrayPaws 재시작 전까지) 다시 묻지 않습니다.
- 토큰은 각 서비스의 공식 도메인(api.anthropic.com, chatgpt.com, cursor.com)으로만 전송되며 저장·기록하지 않습니다.
- 세 API 모두 공개 문서가 없는 내부 엔드포인트라 서비스 쪽 변경으로 동작이 멈출 수 있습니다.
- OpenAI **API 키**(종량제) 사용량은 조직 관리자 키가 필요해 지원하지 않습니다.

#### 사용량 경고 알림

한도 막대(예: Claude 5h, Codex 주간, Cursor 플랜)가 기준(기본 **80%**, **95%**)을 넘으면 macOS 알림을 보냅니다.

- 같은 한도 창에서는 기준마다 한 번만 알리고, 한도가 리셋되면 다시 알립니다.
  알림 기록은 `~/Library/Application Support/TrayPaws/alerts.json` 에 저장되어 TrayPaws 를 다시 켜도 중복 알림이 없습니다.
- **기준의 의미:** 각 한도(Claude · Codex 의 5시간 / 주간 한도, Cursor 의 월 플랜 한도)의 **사용률(%)** 이
  기준 이상이 되면 알립니다. 예) `80% · 95%` → Claude 5시간 한도가 80%를 넘을 때 1번, 95%를 넘을 때 1번(“거의 소진”).
  한도마다 따로 판단하므로 5시간 한도와 주간 한도가 각각 알릴 수 있습니다.
  (메뉴에도 같은 설명이 표시되고, 항목에 마우스를 올리면 자세한 설명이 보입니다.)
- 기준은 메뉴 → **빠른 설정** → **알림**에서 고릅니다: `80% · 95%`(기본) / `70% · 90%` / `50% · 80% · 95%` / `95% 만`.
  끄려면 같은 메뉴의 **AI 사용량 경고** 체크 해제.
- **알림을 누르면** 해당 서비스의 사용량 페이지가 브라우저로 열립니다
  (claude.ai/settings/usage, chatgpt.com/codex/settings/usage, cursor.com/dashboard).
- 첫 알림 때 macOS가 알림 허용을 묻습니다.
- `/Applications/TrayPaws.app` 으로 실행하면 앱 이름(TrayPaws)으로, `cargo run` 으로 실행하면 `osascript`(스크립트 편집기) 알림으로 표시됩니다.

#### CPU 고온 · 배터리 부족 알림

빠른 설정 → 알림 → **CPU 고온 · 배터리 부족** (기본 켬)

- CPU 온도가 **100°C 이상으로 3분 넘게** 유지되면 알립니다 (이후 1시간 동안은 다시 알리지 않음).
  Apple Silicon 은 무거운 작업 중 90°C 대가 흔해서 기준을 높게 잡았습니다.
- 배터리 사용 중 **20%**, **10%** 아래로 내려가면 한 번씩 알립니다. 충전하면 다음 방전 때 다시 알립니다.
- 10초마다 확인하며, 화면이 꺼져 있을 때는 확인하지 않습니다.

색상 경고(70% 주황 / 85% 빨강, 온도 70/85°C, 배터리 20/10%, 충전 중 80% 이상 초록), 메뉴 닫힘 시 최소 수집,
화면 꺼짐 시 절전 주기(애니메이션 5초 / 수집 15초), 배터리 사용 시 수집 주기 2초 등 전력 최적화도 그대로 옮겼습니다.

## 요구 사항

- macOS 11 이상 (Apple Silicon 권장. Intel Mac 에서는 GPU/온도/팬 항목이 0 또는 "팬 없음"으로 보일 수 있음)
- Rust **1.95 이상** — `rust-toolchain.toml`에 **1.95.0**으로 고정되어 있습니다.
  - `rustup`으로 설치했다면 이 폴더에서 `cargo build` 시 1.95.0이 자동 설치·사용됩니다.
    (자동으로 받지 않으면 `rustup toolchain install` 을 한 번 실행하세요.)
  - Homebrew 등으로 설치한 Rust는 이 파일을 무시합니다. `rustc --version`이 1.95 미만이면
    `brew uninstall rust` 후 [rustup](https://rustup.rs)으로 설치하는 것을 권장합니다.
  - 1.95가 필요한 이유: Windows 트레이 라이브러리(tray-icon)가 1.92+, 화면 라이브러리(egui)가 1.95+ 를 요구합니다.

## 빌드

```bash
cd runcat_rust
cargo run --release            # 개발용: 바로 실행 (터미널에 붙어서 동작, Ctrl+C 로 종료)

./scripts/bundle.sh            # target/release/TrayPaws.app 생성
./scripts/bundle.sh universal  # Apple Silicon + Intel 유니버설 바이너리
```

## 사용 방법

### 1. 설치 (`/Applications`로 이동)

**빌드된 앱 받기**: [Releases](https://github.com/veroroot/runcat_rust/releases) 의 `TrayPaws-x.y.z-macos-universal.zip` 을 풀어
`TrayPaws.app` 을 `/Applications` 로 옮깁니다. Apple 공증을 받지 않은 앱이라 처음 열 때
"Apple은 TrayPaws에 악성 코드가 없음을 확인할 수 없습니다" 경고가 뜹니다. 아래 중 하나를 한 번 하세요
(macOS 15 Sequoia 부터는 우클릭 → 열기로 넘어갈 수 없습니다). 새 버전을 받을 때마다 다시 해야 합니다.

- 터미널: `xattr -dr com.apple.quarantine /Applications/TrayPaws.app` (인터넷에서 받은 파일의 격리 표시 제거)
- 또는 한 번 실행해 경고에서 **완료** → **시스템 설정 → 개인정보 보호 및 보안** 아래쪽의 **그래도 열기** →
  다시 실행해 **그래도 열기** 후 암호 / Touch ID 확인

**직접 빌드:**

```bash
cd runcat_rust
./scripts/bundle.sh                          # TrayPaws.app 생성
pkill -x TrayPaws || true                    # 실행 중인 TrayPaws 종료 (없으면 무시)
rm -rf /Applications/TrayPaws.app            # 이전 버전 제거 (처음 설치면 무시됨)
mv target/release/TrayPaws.app /Applications/ # Applications 로 이동
open /Applications/TrayPaws.app              # 실행
```

메뉴 막대에 강아지 아이콘이 나타나면 설치 완료입니다. Dock에는 아이콘이 생기지 않습니다.

### 2. 메뉴 보기

**대시보드 카드** (기본): 메뉴 맨 위 둥근 카드에 CPU · GPU · 메모리 · 디스크 · 배터리 · 네트워크가
한 줄씩 [아이콘] [이름 / 세부 정보] [값 / 미니 그래프 · 막대] 로 표시됩니다 (RunCatNeo 대시보드 레이아웃 참고).
CPU 줄에는 온도 · 팬, GPU 줄에는 Renderer · Tiler 가 함께 나옵니다. 예전 글자 메뉴가 편하면
빠른 설정 → **대시보드 카드로 보기** 체크를 해제하세요.

**언어**: macOS 의 첫 번째 선호 언어가 한국어면 한국어, 그 외에는 영어로 표시합니다.
설정 창 → 일반 → **언어 / Language** 에서 고정할 수 있고, 바꾸면 다시 시작한 뒤 적용됩니다.

**설정 창** (메뉴 → **설정…**, ⌘,): 일반 · 러너 · 메뉴 막대 표시 · 알림 · Claude Desktop 을 한 화면에서 바꿉니다.
메뉴의 **빠른 설정** 하위 메뉴와 같은 값이라 어느 쪽에서 바꿔도 서로 맞춰집니다.

강아지 아이콘을 클릭하면 CPU·GPU·메모리·디스크·배터리·네트워크, Top 프로세스, AI 서비스 사용량, Ollama 상태가 표시됩니다.
메뉴가 열려 있는 동안 1초마다 갱신됩니다. 강아지는 CPU/GPU 부하가 높을수록 빨리 달립니다.

- **AI 소진 예측 · 추이**: 최근 1시간 사용 속도로 계산해, 리셋 전에 다 쓸 것 같으면 한도 줄 끝에
  `· 이 속도면 14:40 소진`(빨강)을 붙입니다. 서비스마다 첫 번째 한도(보통 5시간)의 최근 5시간 추이를
  작은 그래프로 보여 줍니다(주황 선 = 80%). 기록은 TrayPaws 가 켜진 뒤부터 쌓이며, 예측은 10분 이상 기록이 있어야 나옵니다.
- **Top 프로세스**: 줄에 마우스를 올리면 **활성 상태 보기에서 보기** / **종료…** 를 고를 수 있습니다.
  종료는 확인을 받은 뒤 SIGTERM 을 보내며, 그 사이 PID 가 다른 프로세스로 바뀌었으면 보내지 않습니다.
- **잠자기 방지**: `끄기 / 1시간 / 3시간 / 계속`. 켜져 있으면 메뉴 막대에 `☕︎` 가 보입니다.
  화면은 평소대로 꺼지고, 배터리 사용 중 덮개를 닫으면 macOS 가 그래도 잠재웁니다.
- **상태 요약 복사**: CPU · 메모리 · 온도 · 디스크 · 배터리 · 네트워크 · AI 사용량을 텍스트로 클립보드에 복사합니다.
- **상태 색 러너** (설정 → 러너 모양, 기본 켬): 메뉴를 열지 않아도 경고를 알 수 있게 러너를 칠합니다.
  빨강 = AI 한도 95% 이상 · CPU 100°C 이상 · 배터리 10% 이하, 주황 = 80% · 90°C · 20% 이하.
- **달리는 속도 기준** (설정 → 러너 모양): CPU · GPU 중 높은 값(기본) / CPU / GPU / AI 사용량.
- **단축키** (설정, 기본 끔): ⌥⌘R 로 어디서든 메뉴를 엽니다. 접근성 권한이 필요 없고,
  다른 앱이 같은 조합을 쓰고 있으면 등록에 실패했다고 알려 줍니다.

메뉴 구성 (RunCatNeo 대시보드를 참고해 정리):

- 항목마다 SF Symbol 아이콘 (CPU · GPU · 팬 · 메모리 · 디스크 · 네트워크 …)
- AI 서비스는 각 서비스 대표 로고를 단순화해 직접 그린 표식 (Claude 주황 별, Codex 꽃 매듭, Cursor 큐브)
- 그래프에 CPU · GPU 와 함께 **메모리** 사용률 선(보라) 추가
- **설정** 하위 메뉴: 알림 / 메뉴 막대 표시 / 러너 모양 / 로그인 시 자동 실행
- 강아지 아이콘과 메뉴 막대 지표는 ⌘ 를 누른 채 드래그해 위치를 바꿀 수 있고, 재시작해도 그 위치가 유지됩니다.

**러너 모양**: 설정 → 러너 모양에서 **강아지**(기본) · **토끼** · **거북이** · **발바닥** · **사용자 이미지** 중에서 고릅니다.
강아지 · 토끼 · 거북이 · 발바닥은 이 프로젝트용으로 직접 디자인한 실루엣입니다
(`scripts/gen_{dog,rabbit,turtle,paw}_frames.py` 로 생성 → `assets/frames_{dog,rabbit,turtle,paw}/`).
다리 각도 등을 바꾸려면 스크립트의 숫자를 고친 뒤 다시 실행하면 됩니다 (Pillow 필요, 강아지는 pycairo 도 필요).
앱 아이콘은 같은 강아지로 `scripts/gen_app_icon.py` 가 만듭니다.

사용자 이미지 — 직접 만든 PNG 애니메이션을 쓸 수 있습니다:

1. **사용자 이미지 폴더 열기…** → `~/Library/Application Support/TrayPaws/runner/` 가 열립니다.
2. 프레임 PNG 를 이름 순서대로 넣습니다 (예: `frame_0.png` ~ `frame_4.png`, 2 ~ 30장, 장당 512KB 이하).
   투명 배경에 모양만 있으면 되고, 색은 메뉴 막대 색(흰색/검정)으로 바뀝니다. 높이 32px 이 가장 선명합니다.
3. **사용자 이미지**를 고르면 적용됩니다. 이미지를 바꾼 뒤에도 다시 고르면 새로 읽습니다.
   읽지 못하면 이유를 알려 주고 기본 강아지로 돌아갑니다.

**메뉴 막대 표시**: 설정 → **메뉴 막대 표시**에서 러너 옆에 보일 지표를 골라 켭니다 (기본은 모두 꺼짐).

| 항목 | 표시 예 |
|---|---|
| CPU · GPU · 메모리 사용률 | `CPU 23%  GPU 8%  MEM 61%` |
| 네트워크 속도 | `↓1.2M ↑35K` (초당 바이트) |
| Claude · Codex · Cursor 사용량 | `Claude 45%` — 가장 높은 한도 기준, 리셋된 한도 제외 |

2초마다 갱신되고, 사용률은 70% 주황 / 85% 빨강으로 표시됩니다.
네트워크 속도를 켜면 메뉴가 닫혀 있어도 네트워크를 1초마다 측정합니다 (가벼운 시스템 호출).

**저전력 애니메이션**: 모니터가 하나일 때는 매 프레임 아이콘 이미지를 바꾸는 대신 Core Animation 레이어로
러너를 달리게 합니다 (메인 스레드는 1초에 한 번 속도만 조정). 메뉴 막대가 여러 화면에 보이는
다중 모니터에서는 자동으로 기존 방식(이미지 교체)으로 바뀝니다. 러너가 이상하게 보이면 기존 방식으로 고정할 수 있습니다:

```sh
defaults write io.github.veroroot.traypaws legacyIconAnimation -bool true   # 기존 방식 고정
defaults delete io.github.veroroot.traypaws legacyIconAnimation             # 되돌리기
# 적용: TrayPaws 재시작
```

### 3. 로그인 시 자동 실행

1. 메뉴 → **빠른 설정** → **로그인 시 자동 실행**을 체크합니다 (macOS 13 이상).
2. macOS가 허용을 요구하면 시스템 설정 → 일반 → 로그인 항목이 자동으로 열립니다. 거기서 TrayPaws를 켜 주세요.

- `/Applications`에 설치한 `TrayPaws.app`으로 실행했을 때만 사용할 수 있습니다 (`cargo run`으로 실행하면 비활성화).
- 앱 위치를 옮겼다면 체크를 해제했다가 다시 체크하세요.

### 4. 업데이트

**새 버전 알림** (기본 켬, macOS · Windows): 하루 한 번 GitHub 릴리스를 확인해, 새 버전이 있으면
메뉴에 **새 버전 vX.Y.Z — 다운로드…** 항목이 생기고 시스템 알림을 **버전마다 한 번** 보냅니다.
누르면 릴리스 페이지가 열립니다. 다운로드 · 설치는 직접 합니다 (자동 설치하지 않음).

- 확인: 시작하고 1분쯤 뒤 한 번, 이후 하루에 한 번 (`api.github.com` 으로 요청; 토큰 · 개인 정보 없이 "TrayPaws/버전" 만 보냄).
  실패하면 6시간 뒤 다시 확인합니다. 초안 · 사전 릴리스는 대상이 아닙니다.
- 직접 확인: 설정 창 → 일반 → **지금 확인**. 마지막 확인 결과(최신 버전 · 새 버전 · 실패 이유)가 바로 아래에 보입니다.
- 알림이 안 보이면: 설정 창 → 알림 → **테스트 알림 보내기**. 시스템 설정에서 알림이 꺼져 있으면 그 이유가 보입니다.
  새 버전 알림을 보내지 못했으면 나중에 다시 보냅니다.
- 끄기: 빠른 설정 → **새 버전 확인 (하루 1번)**, 또는 설정 창 → 일반.

릴리스 파일로 설치했다면 새 `TrayPaws.app` 으로 교체하면 됩니다. 소스로 빌드했다면:

```bash
cd runcat_rust
git pull
./scripts/bundle.sh
pkill -x TrayPaws || true
rm -rf /Applications/TrayPaws.app
mv target/release/TrayPaws.app /Applications/
open /Applications/TrayPaws.app
```

같은 위치(`/Applications/TrayPaws.app`)에 덮어쓰므로 로그인 시 자동 실행 설정은 그대로 유지됩니다.

**업데이트할 때마다 로그인 항목 · 알림 허용을 다시 묻는다면** — 기본 ad-hoc 서명은 빌드마다 서명이 바뀌어
macOS가 다른 앱으로 볼 수 있습니다. 직접 만든 코드 서명 인증서로 서명하면 계속 같은 앱으로 인식됩니다 (무료, 한 번만 설정):

1. **키체인 접근** 실행 → 메뉴 **키체인 접근 → 인증서 지원 → 인증서 생성…**
2. 이름 `TrayPaws Local`, 신원 유형 **자체 서명 루트**, 인증서 유형 **코드 서명** → 생성
3. 확인: `security find-identity -v -p codesigning` 목록에 `TrayPaws Local` 이 보이면 됩니다.
   (자체 서명 인증서는 "신뢰" 설정이 없으면 `-v` 목록에 안 보일 수 있습니다. 그때는 인증서를 더블클릭 →
   신뢰 → 코드 서명: **항상 신뢰**)
4. 빌드할 때 인증서 이름을 지정합니다:

```bash
CODESIGN_IDENTITY="TrayPaws Local" ./scripts/bundle.sh
```

처음 이 방식으로 바꾼 뒤 한 번은 다시 허용해야 하고, 그 다음 업데이트부터는 묻지 않습니다.

#### RunCat 0.3.x 에서 올라오기

0.4.0 에서 이름이 RunCat 에서 TrayPaws 로 바뀌었습니다. 처음 켤 때 예전 설정 · 알림 기록 · 사용자 러너 이미지를 한 번 복사해 옵니다.

- **macOS**: RunCat 을 종료하고 `/Applications/RunCat.app` 을 지운 뒤 `TrayPaws.app` 을 넣어 실행합니다. macOS 는 이름이 바뀐 앱을
  새 앱으로 보므로 알림 허용과 **로그인 시 자동 실행**은 다시 켜야 하고, Claude Desktop 사용량을 쓰면 키체인도 다시 묻습니다.
- **Windows**: `TrayPaws-Setup-x.y.z.exe` 가 예전 RunCat 을 제거하고 설치합니다. 자동 실행 설정은 이어집니다.
- RunCat 이 실행 중이면 TrayPaws 는 안내만 보여 주고 켜지지 않습니다.
- 예전 설정 폴더(`RunCat-Rust`)는 지우지 않습니다. 필요 없으면 직접 지워도 됩니다.

### 5. 종료 · 제거

- 종료: 메뉴의 **종료** (또는 메뉴를 연 상태에서 ⌘Q)
- 제거: 메뉴 → 설정 → **로그인 시 자동 실행** 체크 해제 → 종료 → `rm -rf /Applications/TrayPaws.app`
  (경고 알림 기록 · 사용자 러너 이미지까지 지우려면 `rm -rf ~/Library/Application\ Support/TrayPaws`)

### 중복 실행 방지

이미 실행 중일 때 다시 실행하면 "이미 실행 중" 안내만 띄우고 종료합니다
(`.app`과 `cargo run` 모두 해당. 사용자별 `$TMPDIR/traypaws.lock` 잠금 파일 사용, 앱이 비정상 종료돼도 잠금은 자동 해제).

## Windows

Windows 10/11 (x64) 에서 작업 표시줄 오른쪽 알림 영역(트레이)에 러너가 달립니다.

### 받기 · 빌드

- **설치 파일 (권장)**: [Releases](https://github.com/veroroot/runcat_rust/releases) 의 `TrayPaws-Setup-x.y.z.exe`.
  관리자 권한 없이 `%LOCALAPPDATA%\Programs\TrayPaws` 에 설치되고, 시작 메뉴 바로가기 · Windows 시작 시 자동 실행 선택 ·
  제어판 제거가 들어 있습니다. 새 버전 설치 파일을 실행하면 실행 중인 TrayPaws 를 끄고 덮어씁니다.
  설치 없이 쓰려면 `TrayPaws-x.y.z-windows-x64.zip` 의 `traypaws.exe`.
- 서명하지 않은 파일이라 처음 실행할 때 "Windows의 PC 보호" 창이 뜨면 **추가 정보 → 실행** 을 누르세요.
  Chrome 이 다운로드를 막으면 `chrome://downloads` 에서 **유지** 를 누르세요.
- **개발 중인 빌드**: GitHub 저장소 → Actions → 최근 CI 실행 → Artifacts 의 `traypaws-windows-x64`.
- **직접 빌드**: [rustup](https://rustup.rs) 과 Visual Studio Build Tools (C++ 빌드 도구) 를 설치한 뒤
  ```powershell
  cd runcat_rust
  cargo build --release          # target\release\traypaws.exe
  ```
- `traypaws.exe` 를 원하는 폴더(예: `%LOCALAPPDATA%\Programs\TrayPaws`)에 두고 실행합니다.
  작업 표시줄의 `^` 안에 숨어 있으면 아이콘을 작업 표시줄로 끌어다 놓으세요.

### 쓰는 법

- 아이콘을 **왼쪽 클릭**하면 작업 표시줄 위에 **대시보드**가 뜹니다. 다른 곳을 누르거나 `Esc` 로 닫힙니다.
  - CPU · GPU · 메모리 최근 1분 그래프, 디스크(C:) · 배터리 막대, 네트워크 그래프
  - AI 사용량(한도별 막대 · 리셋까지 남은 시간 · 소진 예측, 이름을 누르면 사용량 페이지), Ollama
  - 상위 CPU · 메모리 프로세스와 **종료** 버튼 (확인 후 종료; 그 사이 다른 프로그램이 같은 PID 를 받았으면 종료하지 않음)
  - **설정** · **작업 관리자** 버튼
- **오른쪽 클릭**하면 메뉴가 열립니다. 마우스를 올리면 CPU · 메모리 · AI 사용량 요약이 보입니다.
  - 메뉴: 지표 · 상위 프로세스 · AI 사용량 · Ollama, **대시보드 열기**, **설정…**, 잠자기 방지, 빠른 설정, 상태 요약 복사, 작업 관리자 열기.
- **설정 창**: Windows 시작 시 자동 실행, 단축키, 언어, 러너 모양 · 사용자 이미지 폴더, 달리는 속도 기준, 상태 색,
  AI 사용량 경고(기준 선택) · 배터리 부족 알림, Claude Desktop 사용량 표시(기본 꺼짐), 새 버전 확인(기본 켬). 메뉴의 **빠른 설정**에서도 같은 항목을 바꿀 수 있습니다.
- **새 버전 알림**: 새 버전이 있으면 메뉴 맨 위와 대시보드에 다운로드 링크가 생기고 알림을 한 번 보냅니다. 설정 창의 새 버전 **지금 확인** · **테스트 알림 보내기** 도 macOS 와 같습니다.
- **전역 단축키** `Ctrl+Alt+R` (설정에서 켜기): 어디서든 대시보드를 엽니다. 다른 프로그램이 쓰고 있으면 알려 줍니다.
- **사용자 러너 이미지**: 러너 모양 → 사용자 이미지 폴더 열기… 로 `%APPDATA%\TrayPaws\runner` 에 PNG 2 ~ 30장을 넣고
  **사용자 이미지**를 고릅니다 (macOS 와 같은 규칙, 폴더의 README.txt 참고).
- **GPU 사용률**: 작업 관리자와 같은 성능 카운터(GPU Engine)로 재며, 가장 바쁜 엔진 값을 보여 줍니다 (제조사 무관).
- 설정은 `%APPDATA%\TrayPaws\settings.json` 에 저장됩니다.
- AI 로그인 정보: Claude `%USERPROFILE%\.claude\.credentials.json`, Codex `%USERPROFILE%\.codex\auth.json`,
  Cursor `%APPDATA%\Cursor\User\globalStorage\state.vscdb` (macOS 와 같이 읽기만 합니다).

### macOS 와 다른 점

- 트레이에는 글자를 놓을 수 없어 **메뉴 막대 숫자 표시가 없고**, 대신 마우스를 올리면 툴팁으로 보여 줍니다.
- **CPU 온도 · 팬은 표시하지 않습니다** (Windows 에는 관리자 권한 없이 온도를 읽는 표준 방법이 없음).
  그래서 CPU 고온 알림도 없고, 배터리 부족 알림만 있습니다.
- 대시보드는 메뉴 안의 카드가 아니라 트레이 아이콘을 왼쪽 클릭하면 뜨는 작은 창이고, 단축키는 `⌥⌘R` 대신 `Ctrl+Alt+R` 입니다.
- 관리자 권한으로 실행된 프로세스는 종료할 수 없습니다 (TrayPaws 는 일반 권한으로 실행).

## 릴리스 만들기

1. `Cargo.toml` 의 `version` 을 올려 develop 에 반영하고, develop → main 으로 merge 합니다.
2. GitHub → **Releases → Draft a new release** 에서 새 태그(`v` + Cargo.toml 버전, 예: `v0.3.0`, 대상 `main`)를 만들고
   제목 · 노트를 써서 **Publish release** 를 누릅니다. 명령줄로는:
   ```bash
   gh release create v0.4.0 --target main --title "TrayPaws 0.4.0" --notes-file notes.md
   ```
3. Actions 의 **Release** 워크플로가 Windows 설치 파일 · zip, macOS 유니버설 `.app` zip, `SHA256SUMS.txt` 를 만들어
   그 Release 에 올립니다 (10분 안팎). 노트는 그대로 둡니다.
   태그만 push 하는 것으로는 워크플로가 돌지 않습니다 (Release 게시와 겹쳐 두 번 빌드되지 않도록).

## 프로젝트 구조

```
src/
  main.rs          진입점: 수집 스레드 시작 + NSApplication 실행 (Windows 는 win::run)
  migrate.rs       0.3.x(RunCat) 설정 가져오기
  common.rs        macOS · Windows 공용: 러너 프레임, 설정 키, 상태 색 · 요약
  state.rs         스레드 간 공유 상태 (Mutex + Condvar 로 wake/wait)
  collector.rs     백그라운드 수집 루프 (원본 _stats_loop)
  controller.rs    메뉴바 아이콘·메뉴·타이머 (원본 MonitorApp), objc2 define_class
  appkit.rs        AppKit 호출을 모아 둔 얇은 래퍼 (msg_send!)
  runner.rs        러너 애니메이션 (Core Animation 레이어 / 이미지 교체)
  notify/          AI 사용량 · 고온 · 배터리 알림 판단 (공용)
    mac.rs         macOS 전달 (UserNotifications / osascript)
    windows.rs     Windows 전달 (토스트)
  win/             Windows 앱
    app.rs         트레이 아이콘 · 메뉴 · 애니메이션 · 단축키 (tray-icon / muda)
    ui.rs          대시보드 · 설정 창 (egui / eframe, 전용 스레드)
    collector.rs   지표 수집 (sysinfo · GetSystemPowerStatus)
    gpu.rs         GPU 사용률 (PDH 성능 카운터)
    icons.rs       러너 프레임 → 트레이 아이콘
    prefs.rs       설정 파일 (settings.json)
    sys.rs         Win32 도우미 (중복 실행 방지 · 레지스트리 · 잠자기 방지 · 클립보드 · 프로세스 종료 · 단축키)
  logos.rs         Claude / Codex / Cursor 표식 아이콘 렌더링 (tiny-skia)
  power.rs         잠자기 방지 (IOKit 전원 단언)
  i18n.rs          한국어 / 영어 문구 선택
  dashboard.rs     메뉴 맨 위 대시보드 카드 (NSView · NSTextField · NSImageView)
  settings.rs      설정 창 (NSWindow · 체크박스 · 팝업 버튼)
  hotkey.rs        전역 단축키 ⌥⌘R (Carbon RegisterEventHotKey)
  ai/history.rs    AI 사용량 추이 기록과 소진 예측
  graph.rs         CPU/GPU/메모리 스파크라인 PNG 렌더링 (tiny-skia)
  format.rs        막대/숫자 포맷, 애니메이션 간격
  ffi.rs           CoreFoundation / IOKit FFI 선언과 헬퍼
  safe_storage.rs  Claude Desktop 토큰 복호화 (CommonCrypto PBKDF2 · AES-CBC)
  ai/              Claude / Codex / Cursor 사용량 조회 스레드
    claude.rs codex.rs cursor.rs claude_desktop.rs http.rs time.rs
                   update.rs = 새 버전 확인 (GitHub 릴리스, 하루 1번)
                   claude_desktop.rs = Claude Desktop 토큰으로 조회 (Windows · macOS)
  metrics/
    gpu.rs smc.rs thermal.rs battery.rs disk.rs network.rs process.rs ollama.rs
assets/            AppIcon.icns · AppIcon.ico (직접 디자인, scripts/gen_app_icon.py)
  frames_dog/ frames_rabbit/ frames_turtle/ frames_paw/
                   강아지 · 토끼 · 거북이 · 발바닥 프레임 PNG (직접 디자인, scripts/gen_*_frames.py)
scripts/bundle.sh  .app 번들 생성
.github/workflows/ci.yml       macOS · Windows 빌드와 테스트 (경고도 실패), Windows exe · 설치 파일 업로드
.github/workflows/release.yml  태그(v*) push 시 설치 파일 · zip 을 GitHub Release 에 올림
installer/traypaws.iss  Windows 설치 파일 (Inno Setup)
THIRD_PARTY_NOTICES.txt  제3자 저작물 고지 (배포 파일에도 포함)
build.rs           Windows exe 아이콘 · 버전 정보 (assets/AppIcon.ico)
```

## Python 버전과 달라진 점

- **다크 모드 대응**: 원본은 글자색을 거의 검정(0.05)으로 고정해 다크 모드에서 잘 안 보였음 → `labelColor` 사용.
- **그래프 범례**: Pillow로 이미지 안에 글자를 그리던 것을 색상 메뉴 항목(● CPU ● GPU)으로 분리.
- **네트워크 속도**: 원본(psutil 합계)은 루프백(lo0) 트래픽까지 포함했음 → 루프백 제외.
  인터페이스 표시는 IPv4 주소가 있는 활성 인터페이스(en* 우선).
- **빈 메뉴 줄 제거**: 원본의 사용되지 않던 네트워크 하위 항목(빈 줄) 제거.
- **메뉴 열림/닫힘 감지**: 전역 `NSMenuDidBeginTracking` 알림 대신 `NSMenuDelegate` 사용.
- **온도 센서**: 이름이 `tdie`/`tdev`인 센서만 이벤트를 읽음 (원본은 모든 센서를 읽음).
- **Ollama HTTP**: 외부 크레이트 없이 표준 라이브러리 TCP로 HTTP/1.0 요청.
- 화면이 다시 켜지면 애니메이션/수집을 즉시 정상 주기로 복귀.

## 참고

- macOS에는 프로세스별 GPU 사용량을 얻는 공개 API가 없어, Ollama 항목의 Renderer/Tiler는 시스템 전체 값입니다.
  레이어당 VRAM(`≈`)은 추정치입니다.
- 온도(IOHIDEventSystem)는 비공개 API라 macOS 업데이트에 따라 동작이 바뀔 수 있습니다.

## 출처

- **원본 · 아이디어 제공:** [@stchun](https://github.com/stchun) 님의 [runcat_python](https://github.com/stchun/runcat_python)
  - 이 프로젝트는 위 Python 버전의 아이디어와 기능·구조를 원작자의 허락을 받아 Rust로 옮긴 것입니다.
  - 앱의 설정 창 아래쪽에서도 원본 프로젝트로 이동할 수 있습니다.
- **그림:** 강아지 · 토끼 · 거북이 · 발바닥 러너와 앱 아이콘은 이 프로젝트에서 직접 그렸습니다.
  - 0.3.10 까지는 원조 [RunCat](https://kyome.io/runcat/index.html)(Takuto Nakamura, [@Kyome22](https://github.com/Kyome22) 님)의
    고양이 그림(Apache-2.0)을 썼으며, 지금은 들어 있지 않습니다. 고지: [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt)
- **UI 참고:** [runcat-dev/RunCatNeo](https://github.com/runcat-dev/RunCatNeo) (Apache-2.0) — 항목별 아이콘 구성,
  메뉴 막대 지표 표시, 레이어 기반 애니메이션 아이디어를 참고했습니다. 코드는 가져오지 않았습니다.
- **AI 서비스 표식:** Claude · Codex(OpenAI) · Cursor 로고는 각 회사의 상표입니다. 메뉴에서 서비스를 구분하는 용도로만
  모양을 단순화해 직접 그렸으며(`src/logos.rs`), 원본 로고 파일은 포함하지 않습니다.
- **AI 사용량 API 참고:** [steipete/CodexBar](https://github.com/steipete/CodexBar) — Claude / Codex / Cursor 사용량 엔드포인트와 응답 형식 확인에 참고했습니다.
