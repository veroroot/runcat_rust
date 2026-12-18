# RunCat (Rust)

[runcat_python](https://github.com/stchun/runcat_python)을 Rust로 포팅한 macOS 메뉴바 리소스 모니터입니다.
고양이 아이콘이 CPU/GPU 부하에 따라 빨리 달리고, 메뉴를 열면 시스템 상태를 자세히 보여줍니다.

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

색상 경고(70% 주황 / 85% 빨강, 온도 70/85°C, 배터리 20/10%, 충전 중 80% 이상 초록), 메뉴 닫힘 시 최소 수집,
화면 꺼짐 시 절전 주기(애니메이션 5초 / 수집 15초), 배터리 사용 시 수집 주기 2초 등 전력 최적화도 그대로 옮겼습니다.

## 요구 사항

- macOS 11 이상 (Apple Silicon 권장. Intel Mac 에서는 GPU/온도/팬 항목이 0 또는 "팬 없음"으로 보일 수 있음)
- Rust 1.77 이상 (`rustup` 권장)

## 빌드 · 실행

```bash
cd runcat_rust
cargo run --release            # 바로 실행 (터미널에 붙어서 동작)

./scripts/bundle.sh            # target/release/RunCat.app 생성
./scripts/bundle.sh universal  # Apple Silicon + Intel 유니버설
open target/release/RunCat.app
```

로그인 시 자동 실행하려면 `RunCat.app`을 `/Applications`로 옮긴 뒤
시스템 설정 → 일반 → 로그인 항목에 추가하세요.

## 프로젝트 구조

```
src/
  main.rs          진입점: 수집 스레드 시작 + NSApplication 실행
  state.rs         스레드 간 공유 상태 (Mutex + Condvar 로 wake/wait)
  collector.rs     백그라운드 수집 루프 (원본 _stats_loop)
  controller.rs    메뉴바 아이콘·메뉴·타이머 (원본 MonitorApp), objc2 define_class
  appkit.rs        AppKit 호출을 모아 둔 얇은 래퍼 (msg_send!)
  graph.rs         CPU/GPU 스파크라인 PNG 렌더링 (tiny-skia)
  format.rs        막대/숫자 포맷, 애니메이션 간격
  ffi.rs           CoreFoundation / IOKit FFI 선언과 헬퍼
  metrics/
    gpu.rs smc.rs thermal.rs battery.rs disk.rs network.rs process.rs ollama.rs
assets/            고양이 프레임 PNG, AppIcon.icns (원본에서 복사)
scripts/bundle.sh  .app 번들 생성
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
