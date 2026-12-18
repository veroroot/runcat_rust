//! 메뉴바 아이콘 · 메뉴 · 타이머를 담당하는 메인 스레드 컨트롤러 (원본 `MonitorApp` 포팅).
//!
//! - 애니메이션 타이머: 기본 런루프 모드 전용 (메뉴가 열려 추적 모드일 땐 멈춤),
//!   부하에 따라 간격이 바뀌므로 1회성 타이머를 매번 재등록한다.
//! - 메뉴 갱신 타이머: 메뉴가 열려 있는 동안만 1초 주기, common 모드 (메뉴 추적 중에도 동작).
//! - NSMenuDelegate 로 우리 메뉴의 열림/닫힘만 감지.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};

use crate::appkit::{self, Id, Size};
use crate::format::{animation_interval, bar, compact_rate, label, pad_figure, rate, thousands, truncate_pad};
use crate::ai::{self, time::reset_in};
use crate::graph;
use crate::notify;
use crate::runner::{Mode, Runner};
use crate::state::{AiStatus, Shared, State};

const SCREEN_OFF_ANIMATION_INTERVAL: f64 = 5.0;
/// 레이어 모드에서 속도·색을 맞추는 주기 (애니메이션 자체는 Core Animation 이 돌림)
const LAYER_TICK: f64 = 1.0;
/// 메뉴 막대 지표 글자 갱신 최소 간격
const METRICS_BAR_INTERVAL: Duration = Duration::from_secs(2);

const KEY_AI_ALERTS: &str = "aiUsageAlerts";
/// 예전 버전의 "CPU · 메모리 % 표시" 설정 (새 항목별 설정의 초기값으로만 사용)
const KEY_METRICS_BAR_LEGACY: &str = "menuBarMetrics";

/// 메뉴 막대에 표시할 수 있는 지표 (순서 = 표시 순서 = 메뉴 항목 tag)
#[derive(Clone, Copy, PartialEq, Eq)]
enum BarMetric {
    Cpu,
    Gpu,
    Mem,
    Net,
    Ai(usize),
}

const BAR_METRICS: [BarMetric; 7] = [
    BarMetric::Cpu,
    BarMetric::Gpu,
    BarMetric::Mem,
    BarMetric::Net,
    BarMetric::Ai(0),
    BarMetric::Ai(1),
    BarMetric::Ai(2),
];

impl BarMetric {
    fn key(self) -> String {
        match self {
            BarMetric::Cpu => "menuBar.cpu".into(),
            BarMetric::Gpu => "menuBar.gpu".into(),
            BarMetric::Mem => "menuBar.mem".into(),
            BarMetric::Net => "menuBar.net".into(),
            BarMetric::Ai(i) => format!("menuBar.ai.{}", ai::PROVIDERS[i].to_lowercase()),
        }
    }

    fn title(self) -> String {
        match self {
            BarMetric::Cpu => crate::i18n::t("CPU 사용률", "CPU usage").into(),
            BarMetric::Gpu => crate::i18n::t("GPU 사용률", "GPU usage").into(),
            BarMetric::Mem => crate::i18n::t("메모리 사용률", "Memory usage").into(),
            BarMetric::Net => crate::i18n::t("네트워크 속도 (↓ 받기 ↑ 보내기)", "Network speed (↓ down ↑ up)").into(),
            BarMetric::Ai(i) => (if crate::i18n::ko() { format!("{} 사용량 (가장 높은 한도)", ai::PROVIDERS[i]) } else { format!("{} usage (highest limit)", ai::PROVIDERS[i]) }),
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            BarMetric::Cpu => "cpu",
            BarMetric::Gpu => "square.stack.3d.up",
            BarMetric::Mem => "memorychip",
            BarMetric::Net => "network",
            BarMetric::Ai(_) => "sparkles", // 실제로는 서비스 로고를 쓴다 (setup)
        }
    }
}
const KEY_LEGACY_ANIMATION: &str = "legacyIconAnimation";
const ICON_HEIGHT: f64 = 16.0;
const TOP_ROWS: usize = 3;
/// AI 서비스당 메뉴 줄 수: 제목 1 + 한도 막대 최대 4 + 메모 최대 2
const AI_BARS: usize = 4;
const AI_NOTES: usize = 2;

const CAT_PNGS: [&[u8]; 5] = [
    include_bytes!("../assets/frames/frame_0.png"),
    include_bytes!("../assets/frames/frame_1.png"),
    include_bytes!("../assets/frames/frame_2.png"),
    include_bytes!("../assets/frames/frame_3.png"),
    include_bytes!("../assets/frames/frame_4.png"),
];

/// 직접 디자인한 강아지 (scripts/gen_dog_frames.py 로 생성)
const DOG_PNGS: [&[u8]; 5] = [
    include_bytes!("../assets/frames_dog/frame_0.png"),
    include_bytes!("../assets/frames_dog/frame_1.png"),
    include_bytes!("../assets/frames_dog/frame_2.png"),
    include_bytes!("../assets/frames_dog/frame_3.png"),
    include_bytes!("../assets/frames_dog/frame_4.png"),
];

/// 직접 디자인한 토끼 (scripts/gen_rabbit_frames.py)
const RABBIT_PNGS: [&[u8]; 5] = [
    include_bytes!("../assets/frames_rabbit/frame_0.png"),
    include_bytes!("../assets/frames_rabbit/frame_1.png"),
    include_bytes!("../assets/frames_rabbit/frame_2.png"),
    include_bytes!("../assets/frames_rabbit/frame_3.png"),
    include_bytes!("../assets/frames_rabbit/frame_4.png"),
];

/// 직접 디자인한 거북이 (scripts/gen_turtle_frames.py)
const TURTLE_PNGS: [&[u8]; 5] = [
    include_bytes!("../assets/frames_turtle/frame_0.png"),
    include_bytes!("../assets/frames_turtle/frame_1.png"),
    include_bytes!("../assets/frames_turtle/frame_2.png"),
    include_bytes!("../assets/frames_turtle/frame_3.png"),
    include_bytes!("../assets/frames_turtle/frame_4.png"),
];

/// 러너 종류 = 저장값 = 메뉴 항목 tag. 저장값이 바뀌지 않도록 새 러너는 뒤에 번호를 붙인다.
const RUNNER_CAT: usize = 0;
const RUNNER_DOG: usize = 1;
const RUNNER_CUSTOM: usize = 2;
const RUNNER_RABBIT: usize = 3;
const RUNNER_TURTLE: usize = 4;
/// 메뉴에 보이는 순서: (종류, 제목)
const RUNNER_MENU: [(usize, &str, &str); 5] = [
    (RUNNER_CAT, "고양이 (기본)", "Cat (default)"),
    (RUNNER_DOG, "강아지", "Dog"),
    (RUNNER_RABBIT, "토끼", "Rabbit"),
    (RUNNER_TURTLE, "거북이", "Turtle"),
    (RUNNER_CUSTOM, "사용자 이미지", "Custom Images"),
];

/// 활성 상태 보기 앱 열기 (macOS 11+ 는 /System/Applications)
fn open_activity_monitor() {
    for p in ["/System/Applications/Utilities/Activity Monitor.app", "/Applications/Utilities/Activity Monitor.app"] {
        let path = std::path::Path::new(p);
        if path.exists() {
            appkit::open_path(path);
            return;
        }
    }
}

/// 모든 AI 서비스 중 가장 높은 한도 사용률
fn ai_peak_all(s: &State) -> Option<f64> {
    s.ai.iter().filter_map(ai_peak).reduce(f64::max)
}

/// 러너 색: AI 한도 95% · CPU 100°C · 배터리 10% 이하 → 빨강, 80% · 90°C · 20% 이하 → 주황.
fn status_tint(s: &State) -> Option<(f64, f64, f64)> {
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
fn summary_text(s: &State) -> String {
    let mut out = vec![(if crate::i18n::ko() { format!("RunCat 상태 · {}", ai::time::local_clock(ai::time::now_unix())) } else { format!("RunCat status · {}", ai::time::local_clock(ai::time::now_unix())) })];
    out.push((if crate::i18n::ko() { format!("CPU {:.0}% · GPU {:.0}% · 메모리 {:.0}%", s.cpu, s.gpu.device, s.mem) } else { format!("CPU {:.0}% · GPU {:.0}% · Memory {:.0}%", s.cpu, s.gpu.device, s.mem) }));
    if s.thermal.cpu_temp > 0.0 {
        out.push((if crate::i18n::ko() { format!("CPU 온도 {:.0}°C", s.thermal.cpu_temp) } else { format!("CPU temperature {:.0}°C", s.thermal.cpu_temp) }));
    }
    if s.disk.total_gb > 0.0 {
        out.push((if crate::i18n::ko() { format!("디스크 {:.1} / {:.1} GB ({:.0}%)", s.disk.used_gb, s.disk.total_gb, s.disk.pct) } else { format!("Disk {:.1} / {:.1} GB ({:.0}%)", s.disk.used_gb, s.disk.total_gb, s.disk.pct) }));
    }
    if let Some(b) = &s.bat {
        let plugged = if b.plugged { crate::i18n::t(" (전원 연결)", " (plugged in)") } else { "" };
        out.push((if crate::i18n::ko() { format!("배터리 {:.0}%{}", b.pct, plugged) } else { format!("Battery {:.0}%{}", b.pct, plugged) }));
    }
    if !s.net.iface.is_empty() {
        out.push((if crate::i18n::ko() { format!("네트워크 {} ↓{} ↑{}", s.net.iface, rate(s.net.down_kb), rate(s.net.up_kb)) } else { format!("Network {} ↓{} ↑{}", s.net.iface, rate(s.net.down_kb), rate(s.net.up_kb)) }));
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
fn ai_peak(status: &AiStatus) -> Option<f64> {
    let AiStatus::Ok(u) = status else { return None };
    if u.bars.is_empty() {
        return None;
    }
    let now = ai::time::now_unix();
    u.bars.iter().filter(|b| b.reset_at.is_none_or(|r| r > now)).map(|b| b.pct).reduce(f64::max).or(Some(0.0))
}

/// "3분 전", "2시간 전"
fn ago(unix: i64) -> String {
    let secs = (ai::time::now_unix() - unix).max(0);
    match secs {
        s if s < 60 => crate::i18n::t("방금", "just now").into(),
        s if s < 3600 => (if crate::i18n::ko() { format!("{}분 전", s / 60) } else { format!("{}m ago", s / 60) }),
        s if s < 86_400 => (if crate::i18n::ko() { format!("{}시간 전", s / 3600) } else { format!("{}h ago", s / 3600) }),
        s => (if crate::i18n::ko() { format!("{}일 전", s / 86_400) } else { format!("{}d ago", s / 86_400) }),
    }
}

const KEY_ALERT_PRESET: &str = "aiAlertPreset";
const KEY_STATUS_COLOR: &str = "statusColor";
const KEY_SPEED_SOURCE: &str = "speedSource";
const KEY_HOTKEY: &str = "globalHotkey";
const KEY_DASHBOARD: &str = "dashboard";

/// 러너 속도 기준 = 저장값 = 메뉴 tag
const SPEED_SOURCES: [(&str, &str); 4] = [
    ("CPU · GPU 중 높은 값 (기본)", "Higher of CPU · GPU (default)"),
    ("CPU", "CPU"),
    ("GPU", "GPU"),
    ("AI 사용량 (가장 높은 한도)", "AI usage (highest limit)"),
];

/// 잠자기 방지 선택지: (제목, 지속 시간 초; 0 = 끄기, -1 = 계속)
const SLEEP_OPTIONS: [(&str, &str, i64); 4] = [
    ("끄기", "Off", 0),
    ("1시간", "1 hour", 3600),
    ("3시간", "3 hours", 3 * 3600),
    ("계속 (끌 때까지)", "Until turned off", -1),
];

/// (한국어, 영어) 쌍에서 현재 언어 고르기
fn pick<'a>(ko: &'a str, en: &'a str) -> &'a str {
    if crate::i18n::ko() {
        ko
    } else {
        en
    }
}

/// 상태 색: 주황 / 빨강 (macOS 시스템 색과 비슷하게)
const TINT_WARN: (f64, f64, f64) = (1.0, 0.62, 0.04);
const TINT_CRIT: (f64, f64, f64) = (1.0, 0.23, 0.19);

/// AI 사용량 경고 설명 (메뉴 항목 툴팁)
const AI_ALERT_HELP_KO: &str = "각 한도(Claude · Codex 5시간 / 주간, Cursor 월 플랜)의 사용률이 고른 기준을 넘으면 알립니다.\n\
예) 80% · 95%: Claude 5시간 한도가 80%를 넘을 때 1번, 95%를 넘을 때 1번.\n\
같은 한도에서 같은 기준으로는 다시 알리지 않고, 한도가 리셋되면 처음부터 다시 알립니다.\n\
95% 이상은 '거의 소진' 알림으로 표시됩니다. 알림을 누르면 해당 서비스 사용량 페이지가 열립니다.";
const AI_ALERT_HELP_EN: &str = "Alerts when a limit (Claude · Codex 5-hour / weekly, Cursor monthly plan) passes the chosen threshold.\n\
e.g. 80% · 95%: once when the Claude 5-hour limit passes 80%, once more at 95%.\n\
The same threshold is not repeated for the same limit; alerts start over after the limit resets.\n\
95% and above shows as 'almost exhausted'. Click an alert to open that service's usage page.";
const KEY_SYS_ALERTS: &str = "systemAlerts";
/// 예전 버전의 "사용자 이미지 사용" 설정 (runnerKind 가 없을 때만 참고)
const KEY_CUSTOM_RUNNER_LEGACY: &str = "customRunner";
const KEY_RUNNER: &str = "runnerKind";

/// 저장된 알림 설정을 공유 상태에 반영한다. 백그라운드 스레드가 첫 결과를 내기 전에 호출.
pub fn load_alert_settings(shared: &Shared) {
    shared.ai_alerts.store(appkit::defaults_bool(KEY_AI_ALERTS, true), Ordering::Relaxed);
    let preset = usize::try_from(appkit::defaults_int(KEY_ALERT_PRESET)).unwrap_or(0);
    shared.alert_preset.store(preset.min(notify::ALERT_PRESETS.len() - 1), Ordering::Relaxed);
    shared.sys_alerts.store(appkit::defaults_bool(KEY_SYS_ALERTS, true), Ordering::Relaxed);
}

/// AI 서비스 표식 아이콘 (16pt)
fn ai_logo(provider: &str) -> Option<Id> {
    let (png, template) = crate::logos::png(provider)?;
    appkit::image_from_png(&png, Some(Size { width: 16.0, height: 16.0 }), None, template)
}

/// 기본 고양이 프레임
fn default_frames() -> Vec<Id> {
    builtin_frames(&CAT_PNGS)
}

fn builtin_frames(pngs: &[&[u8]]) -> Vec<Id> {
    pngs.iter().filter_map(|png| appkit::image_from_png(png, None, Some(ICON_HEIGHT), true)).collect()
}

/// 콜백에서 패닉이 Objective-C 경계를 넘지 않도록 막는다 (원본 `_safe_callback`).
fn guard(f: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(f)).is_err() {
        eprintln!("runcat: UI callback panicked; ignored");
    }
}

// ── 색상 / 글꼴 ────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Normal,
    Warn,
    Crit,
    Good,
}

/// val 이 crit 이상이면 빨강, warn 이상이면 주황.
fn threshold(val: f64, warn: f64, crit: f64) -> Tone {
    if val >= crit {
        Tone::Crit
    } else if val >= warn {
        Tone::Warn
    } else {
        Tone::Normal
    }
}

/// CPU/GPU/Memory/Disk 사용률 · 온도 공통 임계값 (70 / 85).
fn usage(v: f64) -> Tone {
    threshold(v, 70.0, 85.0)
}

struct Style {
    font: Id,
    color: Id,
}

struct Styles {
    /// 주요 행: Menlo Bold 13
    title: Style,
    /// 하위 행(모노): Menlo 11
    row: Style,
    /// 하위 설명: 시스템 11, 보조색
    sub: Style,
    /// Ollama 모델명: 시스템 Bold 13
    header: Style,
    /// "로드된 모델 없음": 시스템 13, 보조색
    muted: Style,
    legend: Id,
    warn: Id,
    crit: Id,
    good: Id,
    cpu: Id,
    gpu: Id,
    mem: Id,
    /// 메뉴 막대 지표 글꼴 (숫자 고정폭)
    metrics_font: Id,
}

impl Styles {
    fn new() -> Self {
        let label = appkit::label_color();
        let secondary = appkit::secondary_label_color();
        Self {
            title: Style { font: appkit::mono_font(13.0, true), color: label.clone() },
            row: Style { font: appkit::mono_font(11.0, false), color: label.clone() },
            sub: Style { font: appkit::system_font(11.0, false), color: secondary.clone() },
            header: Style { font: appkit::system_font(13.0, true), color: label },
            muted: Style { font: appkit::system_font(13.0, false), color: secondary },
            legend: appkit::system_font(11.0, true),
            warn: appkit::rgb(0.95, 0.5, 0.0),
            crit: appkit::rgb(0.9, 0.1, 0.1),
            good: appkit::rgb(0.1, 0.75, 0.2),
            cpu: appkit::rgb8(graph::CPU_COLOR),
            gpu: appkit::rgb8(graph::GPU_COLOR),
            mem: appkit::rgb8(graph::MEM_COLOR),
            metrics_font: appkit::monospaced_digit_font(12.0, false),
        }
    }

    fn tone(&self, t: Tone) -> Option<&AnyObject> {
        match t {
            Tone::Normal => None,
            Tone::Warn => Some(&*self.warn),
            Tone::Crit => Some(&*self.crit),
            Tone::Good => Some(&*self.good),
        }
    }

    fn set(&self, item: &AnyObject, style: &Style, segs: &[(String, Tone)]) {
        let parts: Vec<(&str, Option<&AnyObject>)> = segs.iter().map(|(t, tone)| (t.as_str(), self.tone(*tone))).collect();
        let astr = appkit::attributed(&parts, &style.font, &style.color);
        appkit::set_attributed_title(item, &astr);
    }

    fn set_text(&self, item: &AnyObject, style: &Style, text: String) {
        self.set(item, style, &[(text, Tone::Normal)]);
    }
}

// ── 메뉴 항목 ──────────────────────────────────────────────────────────

struct Items {
    /// 대시보드 카드 (view 를 담는 메뉴 항목)와 그 아래 구분선
    dash: Id,
    dash_sep: Id,
    /// 클래식 시스템 행 사이의 구분선 (대시보드 모드에서는 숨김)
    classic_seps: Vec<Id>,
    legend: Id,
    graph: Id,
    cpu: Id,
    gpu: Id,
    gpu_sub: Id,
    fan: Id,
    mem: Id,
    top_cpu_hdr: Id,
    top_cpu: Vec<Id>,
    top_mem_hdr: Id,
    top_mem: Vec<Id>,
    disk: Id,
    disk_sub: Id,
    bat: Id,
    bat_sub: Id,
    net: Id,
    ol_model: Id,
    ol_vram: Id,
    ol_arch: Id,
    ol_gpu: Id,
    ol_cpu: Id,
    /// AI 사용량: 서비스별 (제목, 막대들, 메모들)
    ai: Vec<AiRows>,
    ai_sep: Id,
}

struct AiRows {
    title: Id,
    /// 첫 번째 한도의 최근 5시간 추이 그래프
    trend: Id,
    bars: Vec<Id>,
    notes: Vec<Id>,
}

impl Items {
    fn new() -> Self {
        let n = appkit::new_info_item;
        Self {
            dash: n(),
            dash_sep: appkit::separator(),
            classic_seps: (0..7).map(|_| appkit::separator()).collect(),
            legend: n(),
            graph: n(),
            cpu: n(),
            gpu: n(),
            gpu_sub: n(),
            fan: n(),
            mem: n(),
            top_cpu_hdr: n(),
            top_cpu: (0..TOP_ROWS).map(|_| n()).collect(),
            top_mem_hdr: n(),
            top_mem: (0..TOP_ROWS).map(|_| n()).collect(),
            disk: n(),
            disk_sub: n(),
            bat: n(),
            bat_sub: n(),
            net: n(),
            ol_model: n(),
            ol_vram: n(),
            ol_arch: n(),
            ol_gpu: n(),
            ol_cpu: n(),
            ai: ai::PROVIDERS
                .iter()
                .map(|_| AiRows {
                    title: n(),
                    trend: n(),
                    bars: (0..AI_BARS).map(|_| n()).collect(),
                    notes: (0..AI_NOTES).map(|_| n()).collect(),
                })
                .collect(),
            ai_sep: appkit::separator(),
        }
    }

    /// 원본과 같은 순서로 메뉴 구성 (그래프는 맨 위).
    fn build_menu(&self, menu: &AnyObject, extra: &[&Id], quit: &Id) {
        let sep = appkit::separator;
        let add = |i: &Id| appkit::menu_add(menu, i);
        let cs = &self.classic_seps;
        add(&self.dash);
        add(&self.dash_sep);
        add(&self.legend);
        add(&self.graph);
        add(&self.cpu);
        add(&self.gpu);
        add(&self.gpu_sub);
        add(&cs[0]);
        add(&self.fan);
        add(&cs[1]);
        add(&self.mem);
        add(&cs[2]);
        add(&self.top_cpu_hdr);
        self.top_cpu.iter().for_each(|i| add(i));
        add(&self.top_mem_hdr);
        self.top_mem.iter().for_each(|i| add(i));
        add(&cs[3]);
        add(&self.disk);
        add(&self.disk_sub);
        add(&cs[4]);
        add(&self.bat);
        add(&self.bat_sub);
        add(&cs[5]);
        add(&self.net);
        add(&cs[6]);
        for rows in &self.ai {
            add(&rows.title);
            rows.bars.iter().for_each(|i| add(i));
            add(&rows.trend);
            rows.notes.iter().for_each(|i| add(i));
        }
        add(&self.ai_sep);
        add(&self.ol_model);
        add(&self.ol_vram);
        add(&self.ol_arch);
        add(&self.ol_gpu);
        add(&self.ol_cpu);
        add(&sep());
        for item in extra {
            add(item);
        }
        add(quit);
    }
}

impl Items {
    /// 대시보드 / 클래식 표시 전환. 대시보드에서는 시스템 행을 카드 하나로 대신하고
    /// Top 프로세스 · AI · Ollama 는 그대로 메뉴 항목으로 둔다.
    fn set_dashboard(&self, on: bool) {
        appkit::set_hidden(&self.dash, !on);
        appkit::set_hidden(&self.dash_sep, !on);
        let cs = &self.classic_seps;
        let classic: [&Id; 17] = [
            &self.legend,
            &self.graph,
            &self.cpu,
            &self.gpu,
            &self.gpu_sub,
            &cs[0],
            &self.fan,
            &cs[1],
            &self.mem,
            &cs[2],
            &cs[3],
            &self.disk,
            &self.disk_sub,
            &cs[4],
            &self.bat,
            &self.bat_sub,
            &cs[5],
        ];
        for item in classic {
            appkit::set_hidden(item, on);
        }
        appkit::set_hidden(&self.net, on);
    }

    /// 항목별 SF Symbol 아이콘 (RunCatNeo 대시보드처럼 항목을 한눈에 구분).
    /// 구버전 macOS 에 없는 심볼은 다음 후보로, 모두 없으면 아이콘 없이 둔다.
    fn set_icons(&self) {
        let icon = |item: &Id, names: &[&str]| {
            let img = names.iter().find_map(|n| appkit::symbol(n));
            appkit::set_item_image(item, img.as_deref());
        };
        icon(&self.legend, &["chart.xyaxis.line", "waveform.path.ecg"]);
        icon(&self.cpu, &["cpu"]);
        icon(&self.gpu, &["square.stack.3d.up"]);
        icon(&self.fan, &["fanblades", "wind"]);
        icon(&self.mem, &["memorychip"]);
        icon(&self.top_cpu_hdr, &["flame"]);
        icon(&self.top_mem_hdr, &["list.bullet"]);
        icon(&self.disk, &["internaldrive"]);
        icon(&self.net, &["network"]);
        icon(&self.ol_model, &["brain", "cpu"]);
        for (rows, name) in self.ai.iter().zip(ai::PROVIDERS) {
            match ai_logo(name) {
                Some(logo) => appkit::set_item_image(&rows.title, Some(&logo)),
                None => icon(&rows.title, &["sparkles"]),
            }
        }
    }
}

// ── 컨트롤러 ───────────────────────────────────────────────────────────

pub struct Ivars {
    shared: Arc<Shared>,
    status_item: Id,
    menu: Id,
    /// 고양이 애니메이션 (상태 항목 버튼이 없으면 None)
    runner: Option<Runner>,
    anim_interval: Cell<f64>,
    anim_timer: RefCell<Option<Id>>,
    refresh_timer: RefCell<Option<Id>>,
    login_item: Id,
    /// 마지막 등록/해제 시도가 실패했으면 안내 문구
    login_item_error: Cell<Option<&'static str>>,
    /// 설정 하위 메뉴 항목
    ai_alerts_item: Id,
    /// 경고 기준 선택 항목들 (ALERT_PRESETS 순서)
    preset_items: Vec<Id>,
    sys_alerts_item: Id,
    /// 러너 모양: [기본 고양이, 사용자 이미지]
    /// 러너 메뉴 항목 (RUNNER_MENU 순서)
    runner_items: Vec<Id>,
    status_color_item: Id,
    speed_items: Vec<Id>,
    hotkey_item: Id,
    hotkey: RefCell<Option<crate::hotkey::HotKey>>,
    /// 잠자기 방지
    sleep_parent: Id,
    sleep_items: Vec<Id>,
    sleep_guard: RefCell<Option<crate::power::SleepGuard>>,
    /// 끝나는 시각 (unix 초). None = 끌 때까지
    sleep_until: Cell<Option<i64>>,
    dashboard: crate::dashboard::Dashboard,
    dashboard_item: Id,
    /// 설정 창 (처음 열 때 만든다)
    settings_window: RefCell<Option<crate::settings::SettingsWindow>>,
    /// Top 프로세스 행별 (PID, 이름): 0..TOP_ROWS = CPU, 그 뒤 = MEM
    proc_pids: RefCell<Vec<Option<(u32, String)>>>,
    /// "메뉴 막대 표시" 하위 메뉴 항목들 (BAR_METRICS 순서)
    bar_items: Vec<Id>,
    /// 항목별 켜짐 여부 (BAR_METRICS 순서)
    bar_on: RefCell<Vec<bool>>,
    /// 메뉴 막대 지표(CPU·메모리 %)용 두 번째 상태 항목
    metrics_status: RefCell<Option<(Id, Id)>>,
    metrics_updated: Cell<Option<Instant>>,
    items: Items,
    styles: Styles,
}

define_class!(
    // SAFETY: NSObject 는 서브클래싱 제약이 없고, Drop 을 구현하지 않는다.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RunCatRustController"]
    #[ivars = Ivars]
    pub struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    impl Controller {
        #[unsafe(method(animate:))]
        fn on_animate(&self, _timer: &AnyObject) {
            guard(|| self.animate());
        }

        #[unsafe(method(refreshMenu:))]
        fn on_refresh(&self, _timer: &AnyObject) {
            guard(|| self.refresh_menu());
        }

        #[unsafe(method(screenParametersChanged:))]
        fn on_screen_parameters_changed(&self, _n: &AnyObject) {
            guard(|| self.apply_runner_mode());
        }

        #[unsafe(method(toggleAiAlerts:))]
        fn on_toggle_ai_alerts(&self, _sender: &AnyObject) {
            guard(|| self.toggle_ai_alerts());
        }

        #[unsafe(method(selectAlertPreset:))]
        fn on_select_alert_preset(&self, sender: &AnyObject) {
            guard(|| self.select_alert_preset(appkit::item_tag(sender)));
        }

        #[unsafe(method(toggleSystemAlerts:))]
        fn on_toggle_system_alerts(&self, _sender: &AnyObject) {
            guard(|| self.toggle_system_alerts());
        }

        #[unsafe(method(selectRunner:))]
        fn on_select_runner(&self, sender: &AnyObject) {
            guard(|| self.select_runner(usize::try_from(appkit::item_tag(sender)).unwrap_or(RUNNER_CAT), true));
        }

        #[unsafe(method(openRunnerFolder:))]
        fn on_open_runner_folder(&self, _sender: &AnyObject) {
            guard(crate::runner::open_custom_folder);
        }

        #[unsafe(method(toggleDashboard:))]
        fn on_toggle_dashboard(&self, _sender: &AnyObject) {
            guard(|| self.toggle_dashboard());
        }

        #[unsafe(method(openSettings:))]
        fn on_open_settings(&self, _sender: &AnyObject) {
            guard(|| self.open_settings());
        }

        // 설정 창의 팝업 버튼들: 고른 순서(index)를 메뉴의 tag 값으로 바꿔 같은 처리를 한다.
        #[unsafe(method(settingsRunner:))]
        fn on_settings_runner(&self, sender: &AnyObject) {
            guard(|| {
                let idx = usize::try_from(appkit::popup_selected(sender)).unwrap_or(0);
                let kind = RUNNER_MENU.get(idx).map_or(RUNNER_CAT, |r| r.0);
                self.select_runner(kind, true);
            });
        }

        #[unsafe(method(settingsSpeed:))]
        fn on_settings_speed(&self, sender: &AnyObject) {
            guard(|| self.select_speed_source(appkit::popup_selected(sender)));
        }

        #[unsafe(method(settingsLanguage:))]
        fn on_settings_language(&self, sender: &AnyObject) {
            guard(|| self.select_language(appkit::popup_selected(sender)));
        }

        #[unsafe(method(settingsPreset:))]
        fn on_settings_preset(&self, sender: &AnyObject) {
            guard(|| self.select_alert_preset(appkit::popup_selected(sender)));
        }

        #[unsafe(method(toggleStatusColor:))]
        fn on_toggle_status_color(&self, _sender: &AnyObject) {
            guard(|| self.toggle_status_color());
        }

        #[unsafe(method(selectSpeedSource:))]
        fn on_select_speed_source(&self, sender: &AnyObject) {
            guard(|| self.select_speed_source(appkit::item_tag(sender)));
        }

        #[unsafe(method(toggleHotkey:))]
        fn on_toggle_hotkey(&self, _sender: &AnyObject) {
            // borrow 를 먼저 끝내야 set_hotkey 안의 borrow_mut 가 실패하지 않는다.
            guard(|| {
                let on = self.ivars().hotkey.borrow().is_none();
                self.set_hotkey(on, true);
            });
        }

        #[unsafe(method(selectSleep:))]
        fn on_select_sleep(&self, sender: &AnyObject) {
            guard(|| self.select_sleep(appkit::item_tag(sender)));
        }

        #[unsafe(method(copySummary:))]
        fn on_copy_summary(&self, _sender: &AnyObject) {
            guard(|| {
                let text = summary_text(&self.shared().lock());
                appkit::copy_to_clipboard(&text);
            });
        }

        #[unsafe(method(procOpenMonitor:))]
        fn on_proc_open_monitor(&self, _sender: &AnyObject) {
            guard(open_activity_monitor);
        }

        #[unsafe(method(procTerminate:))]
        fn on_proc_terminate(&self, sender: &AnyObject) {
            guard(|| self.terminate_process(appkit::item_tag(sender)));
        }

        #[unsafe(method(toggleBarMetric:))]
        fn on_toggle_bar_metric(&self, sender: &AnyObject) {
            guard(|| self.toggle_bar_metric(appkit::item_tag(sender)));
        }

        #[unsafe(method(toggleLoginItem:))]
        fn on_toggle_login_item(&self, _sender: &AnyObject) {
            guard(|| self.toggle_login_item());
        }

        #[unsafe(method(quit:))]
        fn on_quit(&self, _sender: &AnyObject) {
            let app = appkit::shared_app();
            appkit::terminate(&app);
        }

        // NSMenuDelegate
        #[unsafe(method(menuWillOpen:))]
        fn on_menu_will_open(&self, _menu: &AnyObject) {
            guard(|| self.menu_will_open());
        }

        #[unsafe(method(menuDidClose:))]
        fn on_menu_did_close(&self, _menu: &AnyObject) {
            guard(|| self.menu_did_close());
        }

        // NSWorkspace 알림
        #[unsafe(method(screensDidSleep:))]
        fn on_screens_sleep(&self, _n: &AnyObject) {
            self.shared().screen_off.store(true, Ordering::Relaxed);
        }

        #[unsafe(method(screensDidWake:))]
        fn on_screens_wake(&self, _n: &AnyObject) {
            self.screen_on();
        }
    }
);

impl Controller {
    pub fn new(mtm: MainThreadMarker, shared: Arc<Shared>) -> Retained<Self> {
        let frames = default_frames();
        let status_item = appkit::new_status_item();
        let button = appkit::status_item_button(&status_item);

        let runner = button.map(|b| Runner::new(b, frames));

        let ivars = Ivars {
            shared,
            status_item,
            menu: appkit::new_menu(),
            runner,
            anim_interval: Cell::new(0.5),
            anim_timer: RefCell::new(None),
            refresh_timer: RefCell::new(None),
            login_item: appkit::new_info_item(),
            login_item_error: Cell::new(None),
            ai_alerts_item: appkit::new_info_item(),
            preset_items: notify::ALERT_PRESETS.iter().map(|_| appkit::new_info_item()).collect(),
            sys_alerts_item: appkit::new_info_item(),
            runner_items: RUNNER_MENU.iter().map(|_| appkit::new_info_item()).collect(),
            status_color_item: appkit::new_info_item(),
            speed_items: SPEED_SOURCES.iter().map(|_| appkit::new_info_item()).collect(),
            hotkey_item: appkit::new_info_item(),
            hotkey: RefCell::new(None),
            sleep_parent: appkit::new_info_item(),
            sleep_items: SLEEP_OPTIONS.iter().map(|_| appkit::new_info_item()).collect(),
            sleep_guard: RefCell::new(None),
            sleep_until: Cell::new(None),
            proc_pids: RefCell::new(vec![None; TOP_ROWS * 2]),
            dashboard: crate::dashboard::Dashboard::new(),
            dashboard_item: appkit::new_info_item(),
            settings_window: RefCell::new(None),
            bar_items: BAR_METRICS.iter().map(|_| appkit::new_info_item()).collect(),
            bar_on: RefCell::new(vec![false; BAR_METRICS.len()]),
            metrics_status: RefCell::new(None),
            metrics_updated: Cell::new(None),
            items: Items::new(),
            styles: Styles::new(),
        };
        let this = Self::alloc(mtm).set_ivars(ivars);
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        this.setup();
        this
    }

    fn shared(&self) -> &Shared {
        &self.ivars().shared
    }

    fn target(&self) -> &AnyObject {
        self
    }

    fn setup(&self) {
        let iv = self.ivars();
        let quit = appkit::new_action_item(crate::i18n::t("종료", "Quit RunCat"), sel!(quit:), "q", self.target());
        appkit::set_item_image(&quit, appkit::symbol("power").as_deref());

        // 설정 하위 메뉴
        let settings = appkit::new_info_item();
        appkit::set_title(&settings, crate::i18n::t("설정", "Settings"));
        appkit::set_enabled(&settings, true);
        appkit::set_item_image(&settings, appkit::symbol("gearshape").as_deref());
        let submenu = appkit::new_menu();
        let sub = |title: &str, symbol: &str| {
            let item = appkit::new_info_item();
            appkit::set_title(&item, title);
            appkit::set_enabled(&item, true);
            appkit::set_item_image(&item, appkit::symbol(symbol).as_deref());
            let menu = appkit::new_menu();
            appkit::set_submenu(&item, &menu);
            (item, menu)
        };
        let action = |item: &Id, title: &str, sel: objc2::runtime::Sel, tag: isize| {
            appkit::set_title(item, title);
            appkit::set_action(item, sel, self.target());
            appkit::set_tag(item, tag);
            appkit::set_enabled(item, true);
        };

        // 알림 하위 메뉴: AI 경고 켜기/끄기 + 기준 + 고온 · 배터리
        let (alerts_parent, alerts_menu) = sub(crate::i18n::t("알림", "Notifications"), "bell");
        action(&iv.ai_alerts_item, crate::i18n::t("AI 사용량 경고 (한도 사용률이 기준 이상일 때)", "AI usage alerts (when a limit reaches the threshold)"), sel!(toggleAiAlerts:), 0);
        appkit::set_tooltip(&iv.ai_alerts_item, pick(AI_ALERT_HELP_KO, AI_ALERT_HELP_EN));
        appkit::menu_add(&alerts_menu, &iv.ai_alerts_item);
        // 설명 줄 (선택 불가, 회색)
        for line in [
                crate::i18n::t("    대상: Claude · Codex 의 5시간 / 주간 한도, Cursor 의 월 플랜 한도", "    Limits: Claude · Codex 5-hour / weekly, Cursor monthly plan"),
                crate::i18n::t("    한도마다 기준을 처음 넘을 때 1번 알림 · 한도가 리셋되면 다시 알림", "    Once per threshold per limit · again after the limit resets"),
        ] {
            let info = appkit::new_info_item();
            appkit::set_attributed_title(
                &info,
                &appkit::attributed(&[(line, None)], &iv.styles.sub.font, &iv.styles.sub.color),
            );
            appkit::menu_add(&alerts_menu, &info);
        }
        for (i, item) in iv.preset_items.iter().enumerate() {
            action(item, &(if crate::i18n::ko() { format!("    {} 에서 알림", notify::preset_label(i)) } else { format!("    Alert at {}", notify::preset_label(i)) }), sel!(selectAlertPreset:), i as isize);
            appkit::set_tooltip(item, pick(AI_ALERT_HELP_KO, AI_ALERT_HELP_EN));
            appkit::menu_add(&alerts_menu, item);
        }
        appkit::menu_add(&alerts_menu, &appkit::separator());
        action(
            &iv.sys_alerts_item,
            &(if crate::i18n::ko() { format!("CPU 고온 ({:.0}°C 이상 3분) · 배터리 부족 (20% · 10%)", notify::HOT_TEMP) } else { format!("CPU heat ({:.0}°C+ for 3 min) · low battery (20% · 10%)", notify::HOT_TEMP) }),
            sel!(toggleSystemAlerts:),
            0,
        );
        appkit::menu_add(&alerts_menu, &iv.sys_alerts_item);

        // 러너 모양 하위 메뉴
        let (runner_parent, runner_menu) = sub(crate::i18n::t("러너 모양", "Runner"), "hare");
        for (item, (kind, ko, en)) in iv.runner_items.iter().zip(RUNNER_MENU) {
            action(item, pick(ko, en), sel!(selectRunner:), kind as isize);
        }
        let open_folder = appkit::new_info_item();
        action(&open_folder, crate::i18n::t("사용자 이미지 폴더 열기…", "Open Custom Images Folder…"), sel!(openRunnerFolder:), 0);
        appkit::set_item_image(&open_folder, appkit::symbol("folder").as_deref());
        for item in &iv.runner_items {
            appkit::menu_add(&runner_menu, item);
        }
        appkit::menu_add(&runner_menu, &appkit::separator());
        appkit::menu_add(&runner_menu, &open_folder);
        appkit::menu_add(&runner_menu, &appkit::separator());
        action(&iv.status_color_item, crate::i18n::t("상태 색 표시 (경고 시 주황 · 빨강)", "Status color (orange / red on warnings)"), sel!(toggleStatusColor:), 0);
        appkit::set_tooltip(
            &iv.status_color_item,
            crate::i18n::t("빨강: AI 한도 95% 이상 · CPU 100°C 이상 · 배터리 10% 이하\n주황: AI 한도 80% 이상 · CPU 90°C 이상 · 배터리 20% 이하", "Red: AI limit 95%+ · CPU 100°C+ · battery 10% or less\nOrange: AI limit 80%+ · CPU 90°C+ · battery 20% or less"),
        );
        appkit::menu_add(&runner_menu, &iv.status_color_item);
        let speed_parent = appkit::new_info_item();
        appkit::set_title(&speed_parent, crate::i18n::t("달리는 속도 기준", "Speed Follows"));
        appkit::set_enabled(&speed_parent, true);
        let speed_menu = appkit::new_menu();
        for (i, (item, (ko, en))) in iv.speed_items.iter().zip(SPEED_SOURCES).enumerate() {
            action(item, pick(ko, en), sel!(selectSpeedSource:), i as isize);
            appkit::menu_add(&speed_menu, item);
        }
        appkit::set_submenu(&speed_parent, &speed_menu);
        appkit::menu_add(&runner_menu, &speed_parent);
        // 메뉴 막대 표시 하위 메뉴
        let bar_parent = appkit::new_info_item();
        appkit::set_title(&bar_parent, crate::i18n::t("메뉴 막대 표시", "Menu Bar Display"));
        appkit::set_enabled(&bar_parent, true);
        appkit::set_item_image(&bar_parent, appkit::symbol("menubar.rectangle").as_deref());
        let bar_menu = appkit::new_menu();
        for (i, (metric, item)) in BAR_METRICS.iter().zip(&iv.bar_items).enumerate() {
            appkit::set_title(item, &metric.title());
            let image = match metric {
                BarMetric::Ai(i) => ai_logo(ai::PROVIDERS[*i]),
                _ => appkit::symbol(metric.symbol()),
            };
            appkit::set_item_image(item, image.as_deref());
            appkit::set_action(item, sel!(toggleBarMetric:), self.target());
            appkit::set_tag(item, i as isize);
            appkit::set_enabled(item, true);
            if i == 4 {
                appkit::menu_add(&bar_menu, &appkit::separator());
            }
            appkit::menu_add(&bar_menu, item);
        }
        appkit::set_submenu(&bar_parent, &bar_menu);
        appkit::set_action(&iv.login_item, sel!(toggleLoginItem:), self.target());
        appkit::set_item_image(&iv.login_item, appkit::symbol("arrow.right.circle").as_deref());
        action(
            &iv.hotkey_item,
            &(if crate::i18n::ko() { format!("단축키 {} 로 메뉴 열기", crate::hotkey::DESCRIPTION) } else { format!("Open menu with {}", crate::hotkey::DESCRIPTION) }),
            sel!(toggleHotkey:),
            0,
        );
        appkit::set_item_image(&iv.hotkey_item, appkit::symbol("keyboard").as_deref());
        action(&iv.dashboard_item, crate::i18n::t("대시보드 카드로 보기", "Show Dashboard Card"), sel!(toggleDashboard:), 0);
        appkit::set_item_image(&iv.dashboard_item, appkit::symbol("rectangle.grid.1x2").as_deref());
        let open_settings = appkit::new_action_item(crate::i18n::t("설정 창 열기…", "Open Settings Window…"), sel!(openSettings:), ",", self.target());
        appkit::set_item_image(&open_settings, appkit::symbol("slider.horizontal.3").as_deref());
        for item in [&alerts_parent, &bar_parent, &runner_parent, &iv.dashboard_item, &iv.hotkey_item, &iv.login_item] {
            appkit::menu_add(&submenu, item);
        }
        appkit::menu_add(&submenu, &appkit::separator());
        appkit::menu_add(&submenu, &open_settings);
        appkit::set_submenu(&settings, &submenu);
        appkit::set_title(&settings, crate::i18n::t("빠른 설정", "Quick Settings"));

        // 대시보드 카드
        appkit::set_item_view(&iv.items.dash, &iv.dashboard.view);

        // 잠자기 방지 (최상위 메뉴)
        appkit::set_enabled(&iv.sleep_parent, true);
        appkit::set_item_image(&iv.sleep_parent, appkit::symbol("cup.and.saucer").as_deref());
        let sleep_menu = appkit::new_menu();
        for (i, (item, (ko, en, _))) in iv.sleep_items.iter().zip(SLEEP_OPTIONS).enumerate() {
            action(item, pick(ko, en), sel!(selectSleep:), i as isize);
            appkit::menu_add(&sleep_menu, item);
        }
        appkit::set_submenu(&iv.sleep_parent, &sleep_menu);
        appkit::set_tooltip(
            &iv.sleep_parent,
            crate::i18n::t("자리를 비워도 Mac 이 잠들지 않게 합니다 (화면은 평소대로 꺼짐).\n배터리 사용 중 덮개를 닫으면 macOS 가 그래도 잠재웁니다.", "Keeps the Mac awake while idle (the display still turns off).\nOn battery, closing the lid still puts it to sleep."),
        );
        self.refresh_sleep_items();

        // 상태 요약 복사
        let copy_item = appkit::new_info_item();
        action(&copy_item, crate::i18n::t("상태 요약 복사", "Copy Status Summary"), sel!(copySummary:), 0);
        appkit::set_item_image(&copy_item, appkit::symbol("doc.on.clipboard").as_deref());

        // Top 프로세스 행: 누르면 하위 메뉴 (활성 상태 보기 / 종료…)
        for (i, row) in iv.items.top_cpu.iter().chain(&iv.items.top_mem).enumerate() {
            let menu = appkit::new_menu();
            let open = appkit::new_info_item();
            action(&open, crate::i18n::t("활성 상태 보기에서 보기", "Show in Activity Monitor"), sel!(procOpenMonitor:), i as isize);
            let kill = appkit::new_info_item();
            action(&kill, crate::i18n::t("종료…", "Quit Process…"), sel!(procTerminate:), i as isize);
            appkit::menu_add(&menu, &open);
            appkit::menu_add(&menu, &kill);
            appkit::set_submenu(row, &menu);
            appkit::set_enabled(row, true);
        }

        // 메인 메뉴에서도 바로 설정 창을 열 수 있게 (⌘,)
        let settings_window_item = appkit::new_action_item(crate::i18n::t("설정…", "Settings…"), sel!(openSettings:), ",", self.target());
        appkit::set_item_image(&settings_window_item, appkit::symbol("gearshape.2").as_deref());
        iv.items.build_menu(
            &iv.menu,
            &[&iv.sleep_parent, &copy_item, &settings, &settings_window_item],
            &quit,
        );
        self.apply_dashboard();
        iv.items.set_icons();
        self.refresh_login_item();
        appkit::menu_set_delegate(&iv.menu, self.target());
        appkit::status_item_set_menu(&iv.status_item, &iv.menu);

        // 저장된 설정 적용
        // (알림 설정은 main 에서 load_alert_settings 로 이미 읽어 둠)
        appkit::set_checked(&iv.ai_alerts_item, self.shared().ai_alerts.load(Ordering::Relaxed));
        appkit::set_checked(&iv.sys_alerts_item, self.shared().sys_alerts.load(Ordering::Relaxed));
        self.refresh_alert_items();
        notify::init(appkit::running_from_app_bundle());
        appkit::status_item_set_autosave_name(&iv.status_item, "RunCatRunner");
        // 저장된 러너 (사용자 이미지를 못 읽으면 조용히 고양이로; 시작 시 대화상자는 띄우지 않음)
        let saved = if appkit::defaults_has(KEY_RUNNER) {
            usize::try_from(appkit::defaults_int(KEY_RUNNER)).unwrap_or(RUNNER_CAT)
        } else if appkit::defaults_bool(KEY_CUSTOM_RUNNER_LEGACY, false) {
            RUNNER_CUSTOM
        } else {
            RUNNER_CAT
        };
        self.select_runner(saved, false);
        let legacy = appkit::defaults_bool(KEY_METRICS_BAR_LEGACY, false);
        {
            let mut on = iv.bar_on.borrow_mut();
            for (i, metric) in BAR_METRICS.iter().enumerate() {
                let default = legacy && matches!(metric, BarMetric::Cpu | BarMetric::Mem);
                on[i] = appkit::defaults_bool(&metric.key(), default);
                appkit::set_checked(&iv.bar_items[i], on[i]);
            }
        }
        self.apply_bar_metrics();
        appkit::set_checked(&iv.status_color_item, appkit::defaults_bool(KEY_STATUS_COLOR, true));
        self.refresh_speed_items();
        if appkit::defaults_bool(KEY_HOTKEY, false) {
            self.set_hotkey(true, false);
        }

        // 그래프 범례
        let st = &iv.styles;
        let legend = appkit::attributed(
            &[
                ("  ● CPU", Some(&*st.cpu)),
                ("     ", None),
                ("● GPU", Some(&*st.gpu)),
                ("     ", None),
                ("● MEM", Some(&*st.mem)),
            ],
            &st.legend,
            &st.sub.color,
        );
        appkit::set_attributed_title(&iv.items.legend, &legend);

        // 초기 상태로 한 번 그려둔다.
        self.update_ui();

        for (sel, name) in [
            (sel!(screensDidSleep:), "NSWorkspaceScreensDidSleepNotification"),
            (sel!(screensDidSleep:), "NSWorkspaceWillSleepNotification"),
            (sel!(screensDidWake:), "NSWorkspaceScreensDidWakeNotification"),
            (sel!(screensDidWake:), "NSWorkspaceDidWakeNotification"),
        ] {
            appkit::observe_workspace(self.target(), sel, name);
        }
        // 모니터 연결/해제 → 애니메이션 방식 재선택
        appkit::observe_default_center(
            self.target(),
            sel!(screenParametersChanged:),
            "NSApplicationDidChangeScreenParametersNotification",
        );

        self.apply_runner_mode();
    }

    /// 화면이 하나면 레이어 애니메이션(저전력), 여럿이면 이미지 교체 방식.
    fn apply_runner_mode(&self) {
        if let Some(runner) = &self.ivars().runner {
            // 문제가 있으면 `defaults write local.runcat.rust legacyIconAnimation -bool true` 로 기존 방식 고정
            let legacy = appkit::defaults_bool(KEY_LEGACY_ANIMATION, false);
            runner.set_mode(if legacy || appkit::screen_count() > 1 { Mode::Image } else { Mode::Layer });
        }
        self.schedule_animation(0.1);
    }

    fn toggle_ai_alerts(&self) {
        let iv = self.ivars();
        let on = !self.shared().ai_alerts.load(Ordering::Relaxed);
        self.shared().ai_alerts.store(on, Ordering::Relaxed);
        appkit::defaults_set_bool(KEY_AI_ALERTS, on);
        appkit::set_checked(&iv.ai_alerts_item, on);
        self.refresh_alert_items();
        self.sync_settings();
    }

    fn select_alert_preset(&self, tag: isize) {
        let Ok(idx) = usize::try_from(tag) else { return };
        if idx >= notify::ALERT_PRESETS.len() {
            return;
        }
        self.shared().alert_preset.store(idx, Ordering::Relaxed);
        appkit::defaults_set_int(KEY_ALERT_PRESET, idx as isize);
        self.refresh_alert_items();
        self.sync_settings();
    }

    /// 기준 항목: 선택된 것에 체크, AI 경고가 꺼져 있으면 비활성화
    fn refresh_alert_items(&self) {
        let iv = self.ivars();
        let enabled = self.shared().ai_alerts.load(Ordering::Relaxed);
        let selected = self.shared().alert_preset.load(Ordering::Relaxed);
        for (i, item) in iv.preset_items.iter().enumerate() {
            appkit::set_checked(item, i == selected);
            appkit::set_enabled(item, enabled);
        }
    }

    fn toggle_system_alerts(&self) {
        let on = !self.shared().sys_alerts.load(Ordering::Relaxed);
        self.shared().sys_alerts.store(on, Ordering::Relaxed);
        appkit::defaults_set_bool(KEY_SYS_ALERTS, on);
        appkit::set_checked(&self.ivars().sys_alerts_item, on);
        self.sync_settings();
    }

    /// 러너 모양 선택. 사용자 이미지를 읽지 못하면 고양이로 돌아간다.
    /// `interactive`: 메뉴에서 고른 경우 — 실패 이유를 대화상자로 알려 주고 선택을 저장한다.
    fn select_runner(&self, kind: usize, interactive: bool) {
        let iv = self.ivars();
        let (shown, frames) = match kind {
            RUNNER_DOG => (RUNNER_DOG, builtin_frames(&DOG_PNGS)),
            RUNNER_RABBIT => (RUNNER_RABBIT, builtin_frames(&RABBIT_PNGS)),
            RUNNER_TURTLE => (RUNNER_TURTLE, builtin_frames(&TURTLE_PNGS)),
            RUNNER_CUSTOM => match crate::runner::load_custom_frames(ICON_HEIGHT) {
                Ok(f) => (RUNNER_CUSTOM, f),
                Err(msg) => {
                    if interactive {
                        let app = appkit::shared_app();
                        appkit::show_alert(&app, crate::i18n::t("사용자 이미지를 불러오지 못했습니다.", "Could not load custom images."), &msg);
                    }
                    (RUNNER_CAT, default_frames())
                }
            },
            _ => (RUNNER_CAT, default_frames()),
        };
        if let Some(r) = &iv.runner {
            r.set_frames(frames);
        }
        // 시작 시 사용자 이미지를 못 읽은 경우엔 저장값을 유지해 다음 실행 때 다시 시도한다.
        if interactive {
            appkit::defaults_set_int(KEY_RUNNER, shown as isize);
        }
        for (item, (kind, _, _)) in iv.runner_items.iter().zip(RUNNER_MENU) {
            appkit::set_checked(item, kind == shown);
        }
        self.schedule_animation(0.1);
        self.sync_settings();
    }

    fn open_settings(&self) {
        let iv = self.ivars();
        if iv.settings_window.borrow().is_none() {
            let choices = crate::settings::Choices {
                runners: RUNNER_MENU.iter().map(|r| pick(r.1, r.2)).collect(),
                speeds: SPEED_SOURCES.iter().map(|r| pick(r.0, r.1)).collect(),
                bar_metrics: BAR_METRICS.iter().map(|m| m.title()).collect(),
                presets: (0..notify::ALERT_PRESETS.len()).map(notify::preset_label).collect(),
                sys_alert_title: (if crate::i18n::ko() { format!("CPU 고온 ({:.0}°C 이상 3분) · 배터리 부족 (20% · 10%) 알림", notify::HOT_TEMP) } else { format!("CPU heat ({:.0}°C+ for 3 min) · low battery (20% · 10%) alerts", notify::HOT_TEMP) }),
                hotkey_title: (if crate::i18n::ko() { format!("단축키 {} 로 메뉴 열기", crate::hotkey::DESCRIPTION) } else { format!("Open menu with {}", crate::hotkey::DESCRIPTION) }),
            };
            *iv.settings_window.borrow_mut() = Some(crate::settings::SettingsWindow::new(self.target(), &choices));
        }
        self.sync_settings();
        if let Some(w) = iv.settings_window.borrow().as_ref() {
            w.show();
        }
    }

    /// 설정 창이 열려 있으면 현재 값으로 맞춘다 (설정이 바뀔 때마다 호출).
    fn sync_settings(&self) {
        use appkit::LoginItemStatus as S;
        let iv = self.ivars();
        let window = iv.settings_window.borrow();
        let Some(w) = window.as_ref() else { return };
        let login = appkit::login_item_status();
        let saved_runner = if appkit::defaults_has(KEY_RUNNER) {
            usize::try_from(appkit::defaults_int(KEY_RUNNER)).unwrap_or(RUNNER_CAT)
        } else {
            RUNNER_CAT
        };
        let values = crate::settings::Values {
            login_available: login != S::Unsupported && appkit::running_from_app_bundle(),
            login_on: matches!(login, S::Enabled | S::RequiresApproval),
            hotkey_on: iv.hotkey.borrow().is_some(),
            dashboard_on: self.dashboard_on(),
            runner_index: RUNNER_MENU.iter().position(|r| r.0 == saved_runner).unwrap_or(0),
            speed_index: self.speed_source(),
            status_color_on: appkit::defaults_bool(KEY_STATUS_COLOR, true),
            bar_on: iv.bar_on.borrow().clone(),
            ai_alerts_on: self.shared().ai_alerts.load(Ordering::Relaxed),
            preset_index: self.shared().alert_preset.load(Ordering::Relaxed),
            sys_alerts_on: self.shared().sys_alerts.load(Ordering::Relaxed),
            language_index: {
                let saved = appkit::defaults_string(crate::i18n::KEY_LANGUAGE);
                crate::settings::LANGUAGES.iter().position(|l| l.0 == saved.as_deref()).unwrap_or(0)
            },
        };
        w.sync(&values);
    }

    /// 언어 저장. 메뉴 문구는 시작할 때 만들어지므로 다시 실행해야 적용된다.
    fn select_language(&self, idx: isize) {
        let Some(&(code, _)) = usize::try_from(idx).ok().and_then(|i| crate::settings::LANGUAGES.get(i)) else { return };
        if appkit::defaults_string(crate::i18n::KEY_LANGUAGE).as_deref() == code {
            return;
        }
        appkit::defaults_set_string(crate::i18n::KEY_LANGUAGE, code);
        let app = appkit::shared_app();
        if appkit::confirm(
            &app,
            "RunCat 을 다시 시작할까요? / Restart RunCat?",
            "언어는 다시 시작하면 적용됩니다.\nThe language applies after a restart.",
            "다시 시작 / Restart",
            "나중에 / Later",
        ) {
            appkit::relaunch_app();
        }
    }

    fn dashboard_on(&self) -> bool {
        appkit::defaults_bool(KEY_DASHBOARD, true)
    }

    fn toggle_dashboard(&self) {
        let on = !self.dashboard_on();
        appkit::defaults_set_bool(KEY_DASHBOARD, on);
        self.apply_dashboard();
        self.update_ui();
        self.sync_settings();
    }

    fn apply_dashboard(&self) {
        let iv = self.ivars();
        let on = self.dashboard_on();
        iv.items.set_dashboard(on);
        appkit::set_checked(&iv.dashboard_item, on);
    }

    fn toggle_status_color(&self) {
        let on = !appkit::defaults_bool(KEY_STATUS_COLOR, true);
        appkit::defaults_set_bool(KEY_STATUS_COLOR, on);
        appkit::set_checked(&self.ivars().status_color_item, on);
        if !on {
            if let Some(r) = &self.ivars().runner {
                r.set_tint(None);
            }
        }
        self.sync_settings();
    }

    fn speed_source(&self) -> usize {
        usize::try_from(appkit::defaults_int(KEY_SPEED_SOURCE)).ok().filter(|i| *i < SPEED_SOURCES.len()).unwrap_or(0)
    }

    fn select_speed_source(&self, tag: isize) {
        if let Ok(i) = usize::try_from(tag) {
            if i < SPEED_SOURCES.len() {
                appkit::defaults_set_int(KEY_SPEED_SOURCE, i as isize);
            }
        }
        self.refresh_speed_items();
        self.schedule_animation(0.1);
        self.sync_settings();
    }

    fn refresh_speed_items(&self) {
        let sel = self.speed_source();
        for (i, item) in self.ivars().speed_items.iter().enumerate() {
            appkit::set_checked(item, i == sel);
        }
    }

    /// 전역 단축키 켜기/끄기. 등록에 실패하면(다른 앱이 사용 중) 알려 준다.
    fn set_hotkey(&self, on: bool, interactive: bool) {
        let iv = self.ivars();
        let mut slot = iv.hotkey.borrow_mut();
        *slot = None;
        if on {
            if let Some(button) = appkit::status_item_button(&iv.status_item) {
                *slot = crate::hotkey::HotKey::register(&button);
            }
            if slot.is_none() && interactive {
                drop(slot);
                let app = appkit::shared_app();
                appkit::show_alert(
                    &app,
                    crate::i18n::t("단축키를 등록하지 못했습니다.", "Could not register the shortcut."),
                    &(if crate::i18n::ko() { format!("{} 를 다른 앱이 이미 쓰고 있을 수 있습니다.", crate::hotkey::DESCRIPTION) } else { format!("Another app may already be using {}.", crate::hotkey::DESCRIPTION) }),
                );
                slot = iv.hotkey.borrow_mut();
            }
        }
        let active = slot.is_some();
        drop(slot);
        if interactive {
            appkit::defaults_set_bool(KEY_HOTKEY, active);
        }
        appkit::set_checked(&iv.hotkey_item, active);
        self.sync_settings();
    }

    fn select_sleep(&self, tag: isize) {
        let iv = self.ivars();
        let Some(&(_, _, secs)) = usize::try_from(tag).ok().and_then(|i| SLEEP_OPTIONS.get(i)) else { return };
        *iv.sleep_guard.borrow_mut() = None;
        iv.sleep_until.set(None);
        if secs != 0 {
            match crate::power::SleepGuard::acquire() {
                Some(g) => {
                    *iv.sleep_guard.borrow_mut() = Some(g);
                    iv.sleep_until.set((secs > 0).then(|| ai::time::now_unix() + secs));
                }
                None => {
                    let app = appkit::shared_app();
                    appkit::show_alert(&app, crate::i18n::t("잠자기 방지를 켜지 못했습니다.", "Could not prevent sleep."), crate::i18n::t("macOS 가 전원 설정 변경을 거부했습니다.", "macOS refused the power assertion."));
                }
            }
        }
        self.refresh_sleep_items();
        self.apply_bar_metrics();
    }

    /// 시간이 다 된 잠자기 방지를 끈다 (animate 에서 호출).
    fn expire_sleep(&self) {
        let iv = self.ivars();
        if iv.sleep_until.get().is_some_and(|t| ai::time::now_unix() >= t) && iv.sleep_guard.borrow().is_some() {
            *iv.sleep_guard.borrow_mut() = None;
            iv.sleep_until.set(None);
            self.refresh_sleep_items();
            self.apply_bar_metrics();
        }
    }

    fn sleep_active(&self) -> bool {
        self.ivars().sleep_guard.borrow().is_some()
    }

    fn refresh_sleep_items(&self) {
        let iv = self.ivars();
        let active = self.sleep_active();
        let title = match (active, iv.sleep_until.get()) {
            (false, _) => crate::i18n::t("잠자기 방지", "Prevent Sleep").to_string(),
            (true, Some(t)) => (if crate::i18n::ko() { format!("잠자기 방지 · {}까지", ai::time::local_clock(t)) } else { format!("Prevent Sleep · until {}", ai::time::local_clock(t)) }),
            (true, None) => crate::i18n::t("잠자기 방지 · 켜짐", "Prevent Sleep · On").to_string(),
        };
        appkit::set_title(&iv.sleep_parent, &title);
        appkit::set_checked(&iv.sleep_parent, active);
        // 현재 선택: 꺼져 있으면 "끄기", 켜져 있으면 지속 시간에 맞는 항목
        let selected = if !active {
            0
        } else if iv.sleep_until.get().is_none() {
            SLEEP_OPTIONS.len() - 1
        } else {
            usize::MAX // 시간 지정: 남은 시간이 바뀌므로 체크 표시 없이 제목으로 보여 준다
        };
        for (i, item) in iv.sleep_items.iter().enumerate() {
            appkit::set_checked(item, i == selected);
        }
    }

    /// Top 프로세스 종료 (확인 후 SIGTERM).
    fn terminate_process(&self, tag: isize) {
        let Some((pid, name)) = usize::try_from(tag).ok().and_then(|i| self.ivars().proc_pids.borrow().get(i).cloned().flatten())
        else {
            return;
        };
        let app = appkit::shared_app();
        if pid <= 1 || pid == std::process::id() {
            appkit::show_alert(&app, crate::i18n::t("이 프로세스는 종료할 수 없습니다.", "This process cannot be terminated."), &format!("{name} (PID {pid})"));
            return;
        }
        let ok = appkit::confirm(
            &app,
            &(if crate::i18n::ko() { format!("{name} 을(를) 종료할까요?") } else { format!("Quit {name}?") }),
            &(if crate::i18n::ko() { format!("PID {pid} 에 종료 신호(SIGTERM)를 보냅니다. 저장하지 않은 작업은 사라질 수 있습니다.") } else { format!("Sends SIGTERM to PID {pid}. Unsaved work may be lost.") }),
            crate::i18n::t("종료", "Quit"),
            crate::i18n::t("취소", "Cancel"),
        );
        if !ok {
            return;
        }
        match crate::metrics::process::terminate(pid, &name) {
            Ok(()) => {}
            Err(msg) => appkit::show_alert(&app, crate::i18n::t("프로세스를 종료하지 못했습니다.", "Could not terminate the process."), &msg),
        }
    }

    fn toggle_bar_metric(&self, tag: isize) {
        let iv = self.ivars();
        let Some(metric) = usize::try_from(tag).ok().and_then(|i| BAR_METRICS.get(i).map(|m| (i, *m))) else {
            return;
        };
        let (i, metric) = metric;
        let on = {
            let mut v = iv.bar_on.borrow_mut();
            v[i] = !v[i];
            v[i]
        };
        appkit::defaults_set_bool(&metric.key(), on);
        appkit::set_checked(&iv.bar_items[i], on);
        self.apply_bar_metrics();
        self.sync_settings();
    }

    /// 켜진 지표가 있으면 상태 항목을 만들고, 없으면 없앤다.
    fn apply_bar_metrics(&self) {
        let iv = self.ivars();
        let (any, net) = {
            let on = iv.bar_on.borrow();
            (on.iter().any(|b| *b), BAR_METRICS.iter().zip(on.iter()).any(|(m, b)| *b && *m == BarMetric::Net))
        };
        // 잠자기 방지 중이면 지표를 하나도 안 골랐어도 ☕︎ 표시를 위해 상태 항목을 둔다.
        let any = any || self.sleep_active();
        // 네트워크는 평소 메뉴가 열렸을 때만 측정하므로 수집 스레드에 알린다.
        self.shared().net_in_bar.store(net, Ordering::Relaxed);
        if net {
            self.shared().collector.wake();
        }

        let mut slot = iv.metrics_status.borrow_mut();
        match (any, slot.is_some()) {
            (true, false) => {
                let item = appkit::new_status_item();
                appkit::status_item_set_autosave_name(&item, "RunCatMetrics");
                if let Some(button) = appkit::status_item_button(&item) {
                    *slot = Some((item, button));
                }
            }
            (false, true) => {
                if let Some((item, _)) = slot.take() {
                    appkit::remove_status_item(&item);
                }
            }
            _ => {}
        }
        drop(slot);
        iv.metrics_updated.set(None);
        self.update_metrics_bar();
    }

    /// 메뉴 막대 지표: "CPU 23%  MEM 61%  ↓1.2M ↑35K  Claude 45%"
    /// (사용률은 70% 주황 / 85% 빨강)
    fn update_metrics_bar(&self) {
        let iv = self.ivars();
        let slot = iv.metrics_status.borrow();
        let Some((_, button)) = slot.as_ref() else { return };
        if iv.metrics_updated.get().is_some_and(|t| t.elapsed() < METRICS_BAR_INTERVAL) {
            return;
        }
        iv.metrics_updated.set(Some(Instant::now()));

        // (라벨, 값, 색) 목록
        let mut parts: Vec<(String, String, Tone)> = Vec::new();
        {
            let s = self.shared().lock();
            let on = iv.bar_on.borrow();
            // 폭 고정: "  5%" ~ "100%", "  0K" ~ "1.2M" (메뉴 막대 흔들림 방지)
            let pct = |label: &str, v: f64| (label.to_string(), pad_figure(&format!("{v:.0}%"), 4), usage(v));
            for (metric, _) in BAR_METRICS.iter().zip(on.iter()).filter(|(_, b)| **b) {
                match *metric {
                    BarMetric::Cpu => parts.push(pct("CPU ", s.cpu)),
                    BarMetric::Gpu => parts.push(pct("GPU ", s.gpu.device as f64)),
                    BarMetric::Mem => parts.push(pct("MEM ", s.mem)),
                    BarMetric::Net => parts.push((
                        String::new(),
                        format!(
                            "↓{} ↑{}",
                            pad_figure(&compact_rate(s.net.down_kb), 4),
                            pad_figure(&compact_rate(s.net.up_kb), 4)
                        ),
                        Tone::Normal,
                    )),
                    BarMetric::Ai(i) => {
                        if let Some(v) = ai_peak(&s.ai[i]) {
                            parts.push(pct(&format!("{} ", ai::PROVIDERS[i]), v));
                        }
                    }
                }
            }
        }
        if self.sleep_active() {
            parts.insert(0, (String::new(), "☕\u{FE0E}".into(), Tone::Normal));
        }
        if parts.is_empty() {
            // AI 만 골랐는데 로그인 정보가 없는 경우 등
            parts.push((String::new(), "--".into(), Tone::Normal));
        }

        let st = &iv.styles;
        let mut segs: Vec<(&str, Option<&AnyObject>)> = Vec::new();
        for (i, (label, value, tone)) in parts.iter().enumerate() {
            if i > 0 {
                segs.push(("  ", None));
            }
            segs.push((label.as_str(), None));
            segs.push((value.as_str(), st.tone(*tone)));
        }
        let astr = appkit::attributed(&segs, &st.metrics_font, &st.title.color);
        appkit::set_button_attributed_title(button, &astr);
    }

    fn screen_on(&self) {
        let was_off = self.shared().screen_off.swap(false, Ordering::Relaxed);
        if was_off {
            // 5초 대기 중인 애니메이션/수집을 즉시 정상 주기로 되돌린다.
            self.schedule_animation(0.1);
            self.shared().collector.wake();
            self.shared().ai.wake();
        }
    }

    fn schedule_animation(&self, interval: f64) {
        let iv = self.ivars();
        if let Some(old) = iv.anim_timer.borrow_mut().take() {
            appkit::invalidate_timer(&old);
        }
        iv.anim_interval.set(interval);
        let t = appkit::add_timer(interval, self.target(), sel!(animate:), false, appkit::DEFAULT_MODE);
        *iv.anim_timer.borrow_mut() = Some(t);
    }

    fn animate(&self) {
        let iv = self.ivars();
        let speed_source = self.speed_source();
        let status_color = appkit::defaults_bool(KEY_STATUS_COLOR, true);
        let (menu_open, load, plugged, tint) = {
            let s = self.shared().lock();
            let (cpu, gpu) = (s.cpu, s.gpu.device as f64);
            let load = match speed_source {
                1 => cpu,
                2 => gpu,
                3 => ai_peak_all(&s).unwrap_or(0.0),
                _ => cpu.max(gpu),
            };
            let tint = if status_color { status_tint(&s) } else { None };
            (s.menu_open, load, s.bat.as_ref().map_or(true, |b| b.plugged), tint)
        };
        let screen_off = self.shared().screen_off.load(Ordering::Relaxed);
        if let Some(r) = &iv.runner {
            r.set_tint(tint);
        }
        self.expire_sleep();
        // 배터리 사용 중 + 저부하면 1.5배 느리게
        let interval = animation_interval(load) * if !plugged && load < 20.0 { 1.5 } else { 1.0 };

        if !screen_off {
            self.update_metrics_bar();
        }

        let next = match iv.runner.as_ref().and_then(Runner::mode) {
            Some(Mode::Layer) => {
                // 프레임은 Core Animation 이 넘기므로 여기서는 속도·색만 맞춘다.
                iv.runner.as_ref().unwrap().layer_tick((!screen_off).then_some(interval));
                if screen_off {
                    SCREEN_OFF_ANIMATION_INTERVAL
                } else {
                    LAYER_TICK
                }
            }
            _ => {
                if menu_open {
                    iv.anim_interval.get()
                } else if screen_off {
                    SCREEN_OFF_ANIMATION_INTERVAL
                } else {
                    if let Some(r) = &iv.runner {
                        r.next_frame();
                    }
                    interval
                }
            }
        };
        self.schedule_animation(next);
    }

    fn refresh_menu(&self) {
        let update = {
            let mut s = self.shared().lock();
            let u = s.menu_open && s.needs_update;
            if u {
                s.needs_update = false;
            }
            u
        };
        if update {
            self.update_ui();
        }
        // 메뉴가 열려 있는 동안은 애니메이션 타이머(기본 모드)가 멈추므로 여기서 갱신
        self.update_metrics_bar();
    }

    fn menu_will_open(&self) {
        {
            let mut s = self.shared().lock();
            s.menu_open = true;
            s.menu_just_opened = true;
        }
        self.shared().collector.wake();
        self.shared().ai.wake();
        self.ivars().dashboard.reset();
        self.update_ui();
        // 시스템 설정에서 바뀌었을 수 있으므로 열 때마다 다시 읽는다.
        self.refresh_login_item();

        // 메뉴가 열려 있는 동안에만 1초 갱신 타이머를 돌린다 (닫혀 있을 땐 메인 스레드를 깨우지 않음).
        let iv = self.ivars();
        if iv.refresh_timer.borrow().is_none() {
            let t = appkit::add_timer(1.0, self.target(), sel!(refreshMenu:), true, appkit::COMMON_MODES);
            *iv.refresh_timer.borrow_mut() = Some(t);
        }
    }

    /// "로그인 시 자동 실행" 항목의 체크/문구를 현재 상태에 맞춘다.
    fn refresh_login_item(&self) {
        use appkit::LoginItemStatus as S;
        let iv = self.ivars();
        let item = &iv.login_item;
        let label_text = crate::i18n::t("로그인 시 자동 실행", "Launch at Login");

        let status = appkit::login_item_status();
        if status == S::Unsupported {
            // macOS 12 이하
            appkit::set_hidden(item, true);
            return;
        }
        appkit::set_hidden(item, false);

        if !appkit::running_from_app_bundle() {
            appkit::set_title(item, &(if crate::i18n::ko() { format!("{} (RunCat.app 으로 실행 시 사용 가능)", label_text) } else { format!("{} (available when run as RunCat.app)", label_text) }));
            appkit::set_checked(item, false);
            appkit::set_enabled(item, false);
            return;
        }
        appkit::set_enabled(item, true);
        appkit::set_checked(item, status == S::Enabled);
        let title = match (status, iv.login_item_error.get()) {
            (_, Some(err)) => format!("{label_text} ({err})"),
            (S::RequiresApproval, None) => (if crate::i18n::ko() { format!("{} (시스템 설정에서 허용 필요)", label_text) } else { format!("{} (needs approval in System Settings)", label_text) }),
            _ => label_text.to_string(),
        };
        appkit::set_title(item, &title);
    }

    fn toggle_login_item(&self) {
        use appkit::LoginItemStatus as S;
        let iv = self.ivars();
        let status = appkit::login_item_status();
        let enable = !matches!(status, S::Enabled | S::RequiresApproval);
        let ok = appkit::set_login_item(enable);
        iv.login_item_error.set(match (ok, enable) {
            (true, _) => None,
            (false, true) => Some(crate::i18n::t("등록 실패 — 앱을 /Applications 로 옮긴 뒤 다시 시도", "Failed — move the app to /Applications and retry")),
            (false, false) => Some(crate::i18n::t("해제 실패", "Failed to disable")),
        });
        if enable && ok && appkit::login_item_status() == S::RequiresApproval {
            appkit::open_login_items_settings();
        }
        self.refresh_login_item();
        self.sync_settings();
    }

    fn menu_did_close(&self) {
        self.shared().lock().menu_open = false;
        if let Some(t) = self.ivars().refresh_timer.borrow_mut().take() {
            appkit::invalidate_timer(&t);
        }
    }

    fn update_ui(&self) {
        // 메뉴 추적 루프 안에서 1초마다 불리므로 임시 Cocoa 객체가 쌓이지 않게 풀을 둔다.
        objc2::rc::autoreleasepool(|_| self.update_ui_inner());
    }

    fn update_ui_inner(&self) {
        let snapshot: State = self.shared().lock().clone();
        let iv = self.ivars();
        if self.dashboard_on() {
            iv.dashboard.update(&snapshot);
        } else if let Some(png) = graph::render_png(&snapshot.history) {
            let size = Size { width: graph::GRAPH_W, height: graph::GRAPH_H };
            if let Some(img) = appkit::image_from_png(&png, Some(size), None, false) {
                appkit::set_image(&iv.items.graph, &img);
            }
        }
        self.update_menu(&snapshot);
    }

    fn update_menu(&self, s: &State) {
        let iv = self.ivars();
        let (it, st) = (&iv.items, &iv.styles);
        let n = |t: String| (t, Tone::Normal);
        // 대시보드 모드에서는 숨겨진 클래식 시스템 행을 갱신하지 않는다.
        let classic = !self.dashboard_on();

        if classic {
        // CPU / GPU (+ 온도)
        let (cpu_t, gpu_t) = (s.thermal.cpu_temp, s.thermal.gpu_temp);
        let temp_str = |t: f64| if t > 0.0 { format!("  {t:.0}°C") } else { String::new() };
        st.set(
            &it.cpu,
            &st.title,
            &[
                n(format!("{}{}  ", label("CPU"), bar(s.cpu, 8))),
                (format!("{:.0}%", s.cpu), usage(s.cpu)),
                (temp_str(cpu_t), usage(cpu_t)),
            ],
        );
        let gdev = s.gpu.device as f64;
        st.set(
            &it.gpu,
            &st.title,
            &[
                n(format!("{}{}  ", label("GPU"), bar(gdev, 8))),
                (format!("{}%", s.gpu.device), usage(gdev)),
                (temp_str(gpu_t), usage(gpu_t)),
            ],
        );
        st.set_text(&it.gpu_sub, &st.sub, format!("  Renderer {}%   Tiler {}%", s.gpu.renderer, s.gpu.tiler));

        // Fan
        let fan_pct = |rpm: f64, max: f64| if max > 0.0 { rpm / max * 100.0 } else { 0.0 };
        match s.fans.as_slice() {
            [] => st.set_text(&it.fan, &st.title, (if crate::i18n::ko() { format!("{}팬 없음", label("Fan")) } else { format!("{}no fan", label("Fan")) })),
            [f] => {
                let pct = fan_pct(f.rpm, f.max_rpm);
                st.set(
                    &it.fan,
                    &st.title,
                    &[n(format!("{}{}  ", label("Fan"), bar(pct, 8))), (format!("{:.0} RPM", f.rpm), usage(pct))],
                );
            }
            fans => {
                let mut segs = vec![n(label("Fan"))];
                for (i, f) in fans.iter().enumerate() {
                    if i > 0 {
                        segs.push(n(" / ".into()));
                    }
                    segs.push((format!("F{i} {:.0}", f.rpm), usage(fan_pct(f.rpm, f.max_rpm))));
                }
                segs.push(n(" RPM".into()));
                st.set(&it.fan, &st.title, &segs);
            }
        }

        // Memory
        st.set(
            &it.mem,
            &st.title,
            &[n(format!("{}{}  ", label("Memory"), bar(s.mem, 8))), (format!("{:.0}%", s.mem), usage(s.mem))],
        );

        }

        // Top CPU / Top MEM
        st.set_text(&it.top_cpu_hdr, &st.title, "Top CPU".into());
        st.set_text(&it.top_mem_hdr, &st.title, "Top MEM".into());
        for (i, item) in it.top_cpu.iter().enumerate() {
            match s.top.cpu.get(i) {
                Some((name, val, pid)) => {
                    iv.proc_pids.borrow_mut()[i] = Some((*pid, name.clone()));
                    st.set(
                        item,
                        &st.row,
                        &[n(format!("  {}. {}", i + 1, truncate_pad(name, 18, 19))), (format!("{val:>6.1}%"), usage(*val))],
                    );
                    appkit::set_hidden(item, false);
                }
                None => appkit::set_hidden(item, true),
            }
        }
        for (i, item) in it.top_mem.iter().enumerate() {
            match s.top.mem.get(i) {
                Some((name, mb, pid)) => {
                    iv.proc_pids.borrow_mut()[TOP_ROWS + i] = Some((*pid, name.clone()));
                    let mb_str = thousands(mb.round().max(0.0) as u64);
                    st.set_text(item, &st.row, format!("  {}. {}{mb_str:>6} MB", i + 1, truncate_pad(name, 18, 19)));
                    appkit::set_hidden(item, false);
                }
                None => appkit::set_hidden(item, true),
            }
        }

        if classic {
        // Disk
        st.set(
            &it.disk,
            &st.title,
            &[n(format!("{}{}  ", label("Disk"), bar(s.disk.pct, 8))), (format!("{:.0}%", s.disk.pct), usage(s.disk.pct))],
        );
        st.set_text(&it.disk_sub, &st.sub, (if crate::i18n::ko() { format!("  {:.1} GB / {:.1} GB 사용 중", s.disk.used_gb, s.disk.total_gb) } else { format!("  {:.1} GB / {:.1} GB used", s.disk.used_gb, s.disk.total_gb) }));

        // Battery
        match &s.bat {
            Some(b) => {
                let tone = if b.plugged {
                    if b.pct >= 80.0 {
                        Tone::Good
                    } else {
                        Tone::Normal
                    }
                } else {
                    // 20% 이하 주황, 10% 이하 빨강
                    threshold(100.0 - b.pct, 80.0, 90.0)
                };
                let bolt = if b.plugged { "⚡ " } else { "" };
                st.set(
                    &it.bat,
                    &st.title,
                    &[n(format!("{}{}  {bolt}", label("Battery"), bar(b.pct, 8))), (format!("{:.0}%", b.pct), tone)],
                );
                st.set_text(&it.bat_sub, &st.sub, format!("  {}", b.remain));
                appkit::set_hidden(&it.bat_sub, false);
            }
            None => {
                st.set_text(&it.bat, &st.title, format!("{}N/A", label("Battery")));
                appkit::set_hidden(&it.bat_sub, true);
            }
        }

        // Network
        let iface = if s.net.iface.is_empty() { String::new() } else { format!(" ({})", s.net.iface) };
        st.set_text(
            &it.net,
            &st.title,
            format!("{}↑ {}  ↓ {}{iface}", label("Network"), rate(s.net.up_kb), rate(s.net.down_kb)),
        );

        }

        self.update_ai(s);

        // Ollama
        match &s.ollama_api {
            Some(api) => {
                st.set_text(&it.ol_model, &st.header, format!("Ollama  {}  (ctx {})", api.name, thousands(api.context)));
                let off = api.offload_pct;
                // 100% 미만(CPU 폴백) 주황, 50% 미만 빨강
                st.set(
                    &it.ol_vram,
                    &st.row,
                    &[
                        n(format!("  VRAM {:.1} GB  /  Model {:.1} GB   ", api.vram_gb, api.size_gb)),
                        (format!("(GPU {off:.0}%)"), threshold(100.0 - off, 1.0, 50.0)),
                    ],
                );
                appkit::set_hidden(&it.ol_vram, false);

                let mut parts: Vec<String> = Vec::new();
                if let Some(d) = &s.ollama_details {
                    let layers = if d.layers > 0 { format!("{} layers", d.layers) } else { String::new() };
                    parts.extend([d.arch.clone(), layers, d.params.clone(), d.quant.clone()].into_iter().filter(|p| !p.is_empty()));
                    if d.layers > 0 && api.vram_gb > 0.0 {
                        parts.push(format!("≈{:.2} GB/layer", api.vram_gb / d.layers as f64));
                    }
                }
                if parts.is_empty() {
                    appkit::set_hidden(&it.ol_arch, true);
                } else {
                    st.set_text(&it.ol_arch, &st.sub, format!("  {}", parts.join(" · ")));
                    appkit::set_hidden(&it.ol_arch, false);
                }

                st.set_text(
                    &it.ol_gpu,
                    &st.sub,
                    (if crate::i18n::ko() { format!("  GPU  Renderer {}%  Tiler {}%  (시스템 전체)", s.gpu.renderer, s.gpu.tiler) } else { format!("  GPU  Renderer {}%  Tiler {}%  (system-wide)", s.gpu.renderer, s.gpu.tiler) }),
                );
                appkit::set_hidden(&it.ol_gpu, false);

                match &s.ollama_proc {
                    Some(p) => {
                        st.set_text(&it.ol_cpu, &st.sub, format!("  CPU {:.1}%   MEM {:.0} MB", p.total_cpu, p.mem_mb));
                        appkit::set_hidden(&it.ol_cpu, false);
                    }
                    None => appkit::set_hidden(&it.ol_cpu, true),
                }
            }
            None => {
                st.set_text(&it.ol_model, &st.muted, crate::i18n::t("Ollama: 로드된 모델 없음", "Ollama: no model loaded").into());
                for item in [&it.ol_vram, &it.ol_arch, &it.ol_gpu, &it.ol_cpu] {
                    appkit::set_hidden(item, true);
                }
            }
        }
    }
    /// AI 서비스 사용량 섹션. 로그인 정보가 없는 서비스는 숨긴다.
    fn update_ai(&self, s: &State) {
        let iv = self.ivars();
        let (it, st) = (&iv.items, &iv.styles);
        let mut any_visible = false;

        for ((name, status), rows) in ai::PROVIDERS.iter().zip(&s.ai).zip(&it.ai) {
            let hide_all = || {
                appkit::set_hidden(&rows.title, true);
                appkit::set_hidden(&rows.trend, true);
                rows.bars.iter().chain(&rows.notes).for_each(|i| appkit::set_hidden(i, true));
            };
            match status {
                AiStatus::NotConfigured => hide_all(),
                AiStatus::Error(msg) => {
                    hide_all();
                    st.set(&rows.title, &st.title, &[(label(name), Tone::Normal), (msg.clone(), Tone::Warn)]);
                    appkit::set_hidden(&rows.title, false);
                    any_visible = true;
                }
                AiStatus::Ok(u) => {
                    any_visible = true;
                    let mut title = vec![(label(name), Tone::Normal)];
                    if let Some(plan) = &u.plan {
                        title.push((plan.clone(), Tone::Normal));
                    }
                    if u.stale {
                        title.push(((if crate::i18n::ko() { format!("  (갱신 실패 · {} 값)", ago(u.fetched_at)) } else { format!("  (update failed · from {})", ago(u.fetched_at)) }), Tone::Warn));
                    }
                    st.set(&rows.title, &st.title, &title);
                    appkit::set_hidden(&rows.title, false);

                    for (i, item) in rows.bars.iter().enumerate() {
                        let Some(b) = u.bars.get(i) else {
                            appkit::set_hidden(item, true);
                            continue;
                        };
                        // 리셋 시각이 지났으면 받아 둔 사용률은 더 이상 맞지 않는다 (잠자기 후 등).
                        let was_reset = b.reset_at.is_some_and(|r| r <= ai::time::now_unix());
                        let segs = if was_reset {
                            vec![
                                (format!("  {:<10}{}  ", b.label, bar(0.0, 10)), Tone::Normal),
                                (crate::i18n::t("  리셋됨 · 다음 조회 때 갱신", "  reset · updates on next fetch").to_string(), Tone::Normal),
                            ]
                        } else {
                            let mut tail: Vec<String> = Vec::new();
                            if let Some(extra) = &b.extra {
                                tail.push(extra.clone());
                            }
                            if let Some(r) = b.reset_at {
                                tail.push(reset_in(r));
                            }
                            let tail =
                                if tail.is_empty() { String::new() } else { format!("  · {}", tail.join(" · ")) };
                            let mut segs = vec![
                                (format!("  {:<10}{}  ", b.label, bar(b.pct, 10)), Tone::Normal),
                                (format!("{:>3.0}%", b.pct), usage(b.pct)),
                                (tail, Tone::Normal),
                            ];
                            // 이 속도면 리셋 전에 소진
                            if let Some(eta) = u.forecast.get(i).copied().flatten() {
                                segs.push(((if crate::i18n::ko() { format!("  · 이 속도면 {} 소진", ai::time::local_clock(eta)) } else { format!("  · runs out at {} at this pace", ai::time::local_clock(eta)) }), Tone::Crit));
                            }
                            segs
                        };
                        st.set(item, &st.row, &segs);
                        appkit::set_hidden(item, false);
                    }
                    // 첫 번째 한도의 최근 5시간 추이
                    let trend = graph::render_trend_png(&u.trend, ai::time::now_unix(), graph::CPU_COLOR)
                        .and_then(|png| {
                            let size = Size { width: graph::TREND_W, height: graph::TREND_H };
                            appkit::image_from_png(&png, Some(size), None, false)
                        });
                    match trend {
                        Some(img) => {
                            appkit::set_image(&rows.trend, &img);
                            appkit::set_hidden(&rows.trend, false);
                        }
                        None => appkit::set_hidden(&rows.trend, true),
                    }
                    for (i, item) in rows.notes.iter().enumerate() {
                        match u.notes.get(i) {
                            Some(note) => {
                                st.set_text(item, &st.sub, format!("  {note}"));
                                appkit::set_hidden(item, false);
                            }
                            None => appkit::set_hidden(item, true),
                        }
                    }
                }
            }
        }
        appkit::set_hidden(&it.ai_sep, !any_visible);
    }
}
