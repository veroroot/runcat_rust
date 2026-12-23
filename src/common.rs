//! macOS · Windows 가 함께 쓰는 러너 · 설정 키 · 상태 요약 도우미.
#![cfg_attr(windows, allow(dead_code))]

use crate::ai::{self, time::reset_in};
use crate::format::rate;
use crate::notify;
use crate::state::{AiStatus, State};

/// 설정 저장 키 (macOS: NSUserDefaults, Windows: settings.json)
pub const KEY_AI_ALERTS: &str = "aiUsageAlerts";
pub const KEY_ALERT_PRESET: &str = "aiAlertPreset";
pub const KEY_STATUS_COLOR: &str = "statusColor";
pub const KEY_SPEED_SOURCE: &str = "speedSource";
pub const KEY_HOTKEY: &str = "globalHotkey";
pub const KEY_DASHBOARD: &str = "dashboard";

/// 이 프로젝트와, 아이디어 · 원본을 제공한 stchun 님의 Python 버전 (설정 창 아래쪽 · 새 버전 확인)
/// 저장소 이름을 바꾸기 전 주소. 바꾼 뒤에도 웹 주소는 새 이름으로 넘어가므로 두 경우 모두 열린다.
pub const APP_REPO_URL: &str = "https://github.com/veroroot/runcat_rust";
pub const ORIGINAL_REPO_URL: &str = "https://github.com/stchun/runcat_python";
pub const ORIGINAL_CREDIT_KO: &str = "아이디어 · 원본: stchun / runcat_python";
pub const ORIGINAL_CREDIT_EN: &str = "Idea & original: stchun / runcat_python";

/// 러너 속도 기준 = 저장값 = 메뉴 tag
pub const SPEED_SOURCES: [(&str, &str); 4] = [
    ("CPU · GPU 중 높은 값 (기본)", "Higher of CPU · GPU (default)"),
    ("CPU", "CPU"),
    ("GPU", "GPU"),
    ("AI 사용량 (가장 높은 한도)", "AI usage (highest limit)"),
];

/// 잠자기 방지 선택지: (제목, 지속 시간 초; 0 = 끄기, -1 = 계속)
pub const SLEEP_OPTIONS: [(&str, &str, i64); 4] = [
    ("끄기", "Off", 0),
    ("1시간", "1 hour", 3600),
    ("3시간", "3 hours", 3 * 3600),
    ("계속 (끌 때까지)", "Until turned off", -1),
];

/// (한국어, 영어) 쌍에서 현재 언어 고르기
pub fn pick<'a>(ko: &'a str, en: &'a str) -> &'a str {
    if crate::i18n::ko() {
        ko
    } else {
        en
    }
}

/// 상태 색: 주황 / 빨강 (macOS 시스템 색과 비슷하게)
pub const TINT_WARN: (f64, f64, f64) = (1.0, 0.62, 0.04);
pub const TINT_CRIT: (f64, f64, f64) = (1.0, 0.23, 0.19);

/// AI 사용량 경고 설명 (메뉴 항목 툴팁)
pub const AI_ALERT_HELP_KO: &str = "각 한도(Claude · Codex 5시간 / 주간, Cursor 월 플랜)의 사용률이 고른 기준을 넘으면 알립니다.\n\
예) 80% · 95%: Claude 5시간 한도가 80%를 넘을 때 1번, 95%를 넘을 때 1번.\n\
같은 한도에서 같은 기준으로는 다시 알리지 않고, 한도가 리셋되면 처음부터 다시 알립니다.\n\
95% 이상은 '거의 소진' 알림으로 표시됩니다. 알림을 누르면 해당 서비스 사용량 페이지가 열립니다.";
pub const AI_ALERT_HELP_EN: &str = "Alerts when a limit (Claude · Codex 5-hour / weekly, Cursor monthly plan) passes the chosen threshold.\n\
e.g. 80% · 95%: once when the Claude 5-hour limit passes 80%, once more at 95%.\n\
The same threshold is not repeated for the same limit; alerts start over after the limit resets.\n\
95% and above shows as 'almost exhausted'. Click an alert to open that service's usage page.";
pub const KEY_SYS_ALERTS: &str = "systemAlerts";
/// Claude Desktop 로그인으로도 사용량 조회 (기본 꺼짐)
pub const KEY_CLAUDE_DESKTOP: &str = "claudeDesktopUsage";
/// 새 버전 확인 (하루 1번, 기본 켜짐)
pub const KEY_UPDATE_CHECK: &str = "updateCheck";
#[cfg_attr(windows, allow(dead_code))]
pub const CLAUDE_DESKTOP_HELP_KO: &str = "Claude Code 와 다른 계정을 Desktop 에서 쓸 때, Desktop 의 로그인 정보를 읽어 사용량을 따로 보여 줍니다.\n\
읽기만 하며 갱신하지 않습니다. Claude Code 와 같은 계정이면 Claude 줄만 보입니다.\n\
처음 켜면 macOS 가 키체인 \"Claude Safe Storage\" 접근을 묻습니다 (\"항상 허용\" 권장).";
#[cfg_attr(windows, allow(dead_code))]
pub const CLAUDE_DESKTOP_HELP_EN: &str = "Reads the Claude Desktop login to show its usage separately, for when Desktop uses a different account than Claude Code.\n\
Read-only; never refreshed. If it is the same account as Claude Code, only the Claude row is shown.\n\
The first time, macOS asks for access to the \"Claude Safe Storage\" keychain item (\"Always Allow\" recommended).";
/// 예전 버전의 "사용자 이미지 사용" 설정 (runnerKind 가 없을 때만 참고)
pub const KEY_CUSTOM_RUNNER_LEGACY: &str = "customRunner";
pub const KEY_RUNNER: &str = "runnerKind";

/// 내장 러너 프레임 (PNG, 템플릿: 모양만 쓰고 색은 메뉴 막대 · 작업 표시줄에 맞춘다)
///
/// 기본 러너인 강아지 (scripts/gen_dog_frames.py 로 생성)
pub const DOG_PNGS: [&[u8]; 6] = [
    include_bytes!("../assets/frames_dog/frame_0.png"),
    include_bytes!("../assets/frames_dog/frame_1.png"),
    include_bytes!("../assets/frames_dog/frame_2.png"),
    include_bytes!("../assets/frames_dog/frame_3.png"),
    include_bytes!("../assets/frames_dog/frame_4.png"),
    include_bytes!("../assets/frames_dog/frame_5.png"),
];

/// 직접 디자인한 토끼 (scripts/gen_rabbit_frames.py)
pub const RABBIT_PNGS: [&[u8]; 5] = [
    include_bytes!("../assets/frames_rabbit/frame_0.png"),
    include_bytes!("../assets/frames_rabbit/frame_1.png"),
    include_bytes!("../assets/frames_rabbit/frame_2.png"),
    include_bytes!("../assets/frames_rabbit/frame_3.png"),
    include_bytes!("../assets/frames_rabbit/frame_4.png"),
];

/// 직접 디자인한 거북이 (scripts/gen_turtle_frames.py)
pub const TURTLE_PNGS: [&[u8]; 5] = [
    include_bytes!("../assets/frames_turtle/frame_0.png"),
    include_bytes!("../assets/frames_turtle/frame_1.png"),
    include_bytes!("../assets/frames_turtle/frame_2.png"),
    include_bytes!("../assets/frames_turtle/frame_3.png"),
    include_bytes!("../assets/frames_turtle/frame_4.png"),
];

/// 발바닥 (scripts/gen_paw_frames.py). 정사각형이라 Windows 트레이에서 가장 크게 보인다.
pub const PAW_PNGS: [&[u8]; 6] = [
    include_bytes!("../assets/frames_paw/frame_0.png"),
    include_bytes!("../assets/frames_paw/frame_1.png"),
    include_bytes!("../assets/frames_paw/frame_2.png"),
    include_bytes!("../assets/frames_paw/frame_3.png"),
    include_bytes!("../assets/frames_paw/frame_4.png"),
    include_bytes!("../assets/frames_paw/frame_5.png"),
];

/// 러너 종류 = 저장값 = 메뉴 항목 tag. 저장값이 바뀌지 않도록 새 러너는 뒤에 번호를 붙인다.
/// 0 은 0.3.x 의 고양이였다: 저장된 0 은 모르는 값처럼 기본 러너로 읽으며, 다시 쓰지 않는다.
pub const RUNNER_DOG: usize = 1;
pub const RUNNER_CUSTOM: usize = 2;
pub const RUNNER_RABBIT: usize = 3;
pub const RUNNER_TURTLE: usize = 4;
pub const RUNNER_PAW: usize = 5;
pub const RUNNER_DEFAULT: usize = RUNNER_DOG;
/// 메뉴에 보이는 순서: (종류, 제목)
pub const RUNNER_MENU: [(usize, &str, &str); 5] = [
    (RUNNER_DOG, "강아지 (기본)", "Dog (default)"),
    (RUNNER_RABBIT, "토끼", "Rabbit"),
    (RUNNER_TURTLE, "거북이", "Turtle"),
    (RUNNER_PAW, "발바닥", "Paw"),
    (RUNNER_CUSTOM, "사용자 이미지", "Custom Images"),
];

/// 모든 AI 서비스 중 가장 높은 한도 사용률
pub fn ai_peak_all(s: &State) -> Option<f64> {
    s.ai.iter().filter_map(ai_peak).reduce(f64::max)
}

/// 러너 색: AI 한도 95% · CPU 100°C · 배터리 10% 이하 → 빨강, 80% · 90°C · 20% 이하 → 주황.
pub fn status_tint(s: &State) -> Option<(f64, f64, f64)> {
    let ai = ai_peak_all(s).unwrap_or(0.0);
    let temp = s.thermal.cpu_temp;
    let bat = s.bat.as_ref().filter(|b| !b.plugged).map_or(100.0, |b| b.pct);
    if ai >= 95.0 || temp >= notify::HOT_TEMP || bat <= 10.0 {
        Some(TINT_CRIT)
    } else if ai >= 80.0 || temp >= 90.0 || bat <= 20.0 {
        Some(TINT_WARN)
    } else {
        None
    }
}

/// 클립보드용 상태 요약
pub fn summary_text(s: &State) -> String {
    let mut out = vec![crate::tr!("TrayPaws 상태 · {}", "TrayPaws status · {}", ai::time::local_clock(ai::time::now_unix()))];
    out.push(crate::tr!("CPU {:.0}% · GPU {:.0}% · 메모리 {:.0}%", "CPU {:.0}% · GPU {:.0}% · Memory {:.0}%", s.cpu, s.gpu.device, s.mem));
    if s.thermal.cpu_temp > 0.0 {
        out.push(crate::tr!("CPU 온도 {:.0}°C", "CPU temperature {:.0}°C", s.thermal.cpu_temp));
    }
    if s.disk.total_gb > 0.0 {
        out.push(crate::tr!("디스크 {:.1} / {:.1} GB ({:.0}%)", "Disk {:.1} / {:.1} GB ({:.0}%)", s.disk.used_gb, s.disk.total_gb, s.disk.pct));
    }
    if let Some(b) = &s.bat {
        let plugged = if b.plugged { crate::i18n::t(" (전원 연결)", " (plugged in)") } else { "" };
        out.push(crate::tr!("배터리 {:.0}%{}", "Battery {:.0}%{}", b.pct, plugged));
    }
    if !s.net.iface.is_empty() {
        out.push(crate::tr!("네트워크 {} ↓{} ↑{}", "Network {} ↓{} ↑{}", s.net.iface, rate(s.net.down_kb), rate(s.net.up_kb)));
    }
    for (name, status) in ai::PROVIDERS.iter().zip(&s.ai) {
        if let AiStatus::Ok(u) = status {
            let bars: Vec<String> = u
                .bars
                .iter()
                .map(|b| {
                    let reset = b.reset_at.map(|r| format!(" ({})", reset_in(r))).unwrap_or_default();
                    format!("{} {:.0}%{reset}", b.label, b.pct)
                })
                .collect();
            let plan = u.plan.as_deref().map(|p| format!(" {p}")).unwrap_or_default();
            out.push(format!("{name}{plan}: {}", bars.join(", ")));
        }
    }
    out.join("\n")
}

/// AI 서비스의 가장 높은 한도 사용률 (리셋 시각이 지난 한도는 제외). 값이 없으면 None.
pub fn ai_peak(status: &AiStatus) -> Option<f64> {
    let AiStatus::Ok(u) = status else { return None };
    if u.bars.is_empty() {
        return None;
    }
    let now = ai::time::now_unix();
    u.bars.iter().filter(|b| b.reset_at.is_none_or(|r| r > now)).map(|b| b.pct).reduce(f64::max).or(Some(0.0))
}

/// "3분 전", "2시간 전"
pub fn ago(unix: i64) -> String {
    let secs = (ai::time::now_unix() - unix).max(0);
    match secs {
        s if s < 60 => crate::i18n::t("방금", "just now").into(),
        s if s < 3600 => crate::tr!("{}분 전", "{}m ago", s / 60),
        s if s < 86_400 => crate::tr!("{}시간 전", "{}h ago", s / 3600),
        s => crate::tr!("{}일 전", "{}d ago", s / 86_400),
    }
}

// ── 사용자 러너 이미지 (%APPDATA% / Application Support 의 runner 폴더) ──

/// 사용자 이미지 개수 · 파일 크기 제한
pub const CUSTOM_MIN_FRAMES: usize = 2;
pub const CUSTOM_MAX_FRAMES: usize = 30;
pub const CUSTOM_MAX_BYTES: u64 = 512 * 1024;

pub const CUSTOM_README: &str = "\
TrayPaws 사용자 러너 이미지 / TrayPaws custom runner images

[한국어]
이 폴더에 애니메이션 프레임 PNG 를 넣고, 메뉴 → 빠른 설정 → 러너 모양 → 사용자 이미지 를 고르세요.
- 파일 이름 순서대로 재생됩니다 (예: frame_0.png, frame_1.png, ...). 2 ~ 30장.
- 투명 배경 PNG. 색은 무시되고 모양(불투명한 부분)만 쓰여 메뉴 막대 · 작업 표시줄 색(흰색/검정)으로 칠해집니다.
- 높이는 16pt 로 맞춰집니다. 32px 높이(Retina 2배)로 만들면 가장 선명합니다. (Windows 는 아이콘 칸에 맞춰 줄임)
- 모든 프레임의 크기를 같게 하세요. 파일 하나는 512KB 이하.
- 이미지를 바꾼 뒤에는 메뉴에서 '사용자 이미지' 를 다시 고르면 새로 읽습니다.

[English]
Put animation frame PNGs in this folder, then choose Menu → Quick Settings → Runner → Custom Images.
- Frames play in file-name order (e.g. frame_0.png, frame_1.png, ...). 2 to 30 frames.
- Transparent PNGs. Colors are ignored; only the shape (opaque pixels) is used, painted in the menu bar / taskbar color.
- Height is scaled to 16pt. 32px tall images (2x Retina) look sharpest. (Windows fits them into the icon square)
- Keep all frames the same size, each file 512KB or smaller.
- After changing the images, choose 'Custom Images' again to reload them.
";

pub fn custom_dir() -> Option<std::path::PathBuf> {
    crate::notify::support_path("runner")
}

/// 폴더를 만들고 안내문을 넣어 둔다. 여는 것은 OS 별 코드가 한다.
pub fn prepare_custom_folder() -> Option<std::path::PathBuf> {
    let dir = custom_dir()?;
    let _ = std::fs::create_dir_all(&dir);
    let readme = dir.join(crate::i18n::t("사용법.txt", "README.txt"));
    if !readme.exists() {
        let _ = std::fs::write(&readme, CUSTOM_README);
    }
    Some(dir)
}

/// 사용자 폴더의 PNG 프레임을 이름 순으로 읽는다. 실패하면 사용자에게 보여 줄 이유.
pub fn load_custom_pngs<T>(decode: impl Fn(&[u8]) -> Option<T>) -> Result<Vec<T>, String> {
    let dir = custom_dir().ok_or(crate::i18n::t("홈 폴더를 찾을 수 없습니다.", "Home folder not found."))?;
    let hint = crate::tr!("폴더: {}\n(메뉴 → 빠른 설정 → 러너 모양 → 사용자 이미지 폴더 열기… 의 사용법.txt 참고)", "Folder: {}\n(see README.txt via Menu → Quick Settings → Runner → Open Custom Images Folder…)", dir.display());
    let entries = std::fs::read_dir(&dir).map_err(|_| crate::tr!("폴더가 없습니다.\n{hint}", "The folder does not exist.\n{hint}"))?;
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")) && p.is_file())
        .collect();
    paths.sort();
    if paths.len() < CUSTOM_MIN_FRAMES || paths.len() > CUSTOM_MAX_FRAMES {
        let n = paths.len();
        return Err(crate::tr!("PNG 파일이 {n}장 있습니다. {CUSTOM_MIN_FRAMES} ~ {CUSTOM_MAX_FRAMES}장이 필요합니다.\n{hint}", "Found {n} PNG files; {CUSTOM_MIN_FRAMES} to {CUSTOM_MAX_FRAMES} are required.\n{hint}"));
    }
    let mut frames = Vec::with_capacity(paths.len());
    for p in &paths {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(u64::MAX);
        if size > CUSTOM_MAX_BYTES {
            return Err(crate::tr!("{name} 이(가) 너무 큽니다 (512KB 이하).\n{hint}", "{name} is too large (max 512KB).\n{hint}"));
        }
        let bytes = std::fs::read(p).map_err(|_| crate::tr!("{name} 을(를) 읽을 수 없습니다.\n{hint}", "Cannot read {name}.\n{hint}"))?;
        let img = decode(&bytes)
            .ok_or_else(|| crate::tr!("{name} 은(는) 올바른 PNG 가 아닙니다.\n{hint}", "{name} is not a valid PNG.\n{hint}"))?;
        frames.push(img);
    }
    Ok(frames)
}
