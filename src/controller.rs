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
            BarMetric::Cpu => "CPU 사용률".into(),
            BarMetric::Gpu => "GPU 사용률".into(),
            BarMetric::Mem => "메모리 사용률".into(),
            BarMetric::Net => "네트워크 속도 (↓ 받기 ↑ 보내기)".into(),
            BarMetric::Ai(i) => format!("{} 사용량 (가장 높은 한도)", ai::PROVIDERS[i]),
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
const RUNNER_MENU: [(usize, &str); 5] = [
    (RUNNER_CAT, "고양이 (기본)"),
    (RUNNER_DOG, "강아지"),
    (RUNNER_RABBIT, "토끼"),
    (RUNNER_TURTLE, "거북이"),
    (RUNNER_CUSTOM, "사용자 이미지"),
];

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
        s if s < 60 => "방금".into(),
        s if s < 3600 => format!("{}분 전", s / 60),
        s if s < 86_400 => format!("{}시간 전", s / 3600),
        s => format!("{}일 전", s / 86_400),
    }
}

const KEY_ALERT_PRESET: &str = "aiAlertPreset";

/// AI 사용량 경고 설명 (메뉴 항목 툴팁)
const AI_ALERT_HELP: &str = "각 한도(Claude · Codex 5시간 / 주간, Cursor 월 플랜)의 사용률이 고른 기준을 넘으면 알립니다.\n\
예) 80% · 95%: Claude 5시간 한도가 80%를 넘을 때 1번, 95%를 넘을 때 1번.\n\
같은 한도에서 같은 기준으로는 다시 알리지 않고, 한도가 리셋되면 처음부터 다시 알립니다.\n\
95% 이상은 '거의 소진' 알림으로 표시됩니다. 알림을 누르면 해당 서비스 사용량 페이지가 열립니다.";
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
    fn build_menu(&self, menu: &AnyObject, settings: &Id, quit: &Id) {
        let sep = appkit::separator;
        let add = |i: &Id| appkit::menu_add(menu, i);
        add(&self.legend);
        add(&self.graph);
        add(&self.cpu);
        add(&self.gpu);
        add(&self.gpu_sub);
        add(&sep());
        add(&self.fan);
        add(&sep());
        add(&self.mem);
        add(&sep());
        add(&self.top_cpu_hdr);
        self.top_cpu.iter().for_each(|i| add(i));
        add(&self.top_mem_hdr);
        self.top_mem.iter().for_each(|i| add(i));
        add(&sep());
        add(&self.disk);
        add(&self.disk_sub);
        add(&sep());
        add(&self.bat);
        add(&self.bat_sub);
        add(&sep());
        add(&self.net);
        add(&sep());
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
        add(settings);
        add(quit);
    }
}

impl Items {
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
        let quit = appkit::new_action_item("종료", sel!(quit:), "q", self.target());
        appkit::set_item_image(&quit, appkit::symbol("power").as_deref());

        // 설정 하위 메뉴
        let settings = appkit::new_info_item();
        appkit::set_title(&settings, "설정");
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
        let (alerts_parent, alerts_menu) = sub("알림", "bell");
        action(&iv.ai_alerts_item, "AI 사용량 경고 (한도 사용률이 기준 이상일 때)", sel!(toggleAiAlerts:), 0);
        appkit::set_tooltip(&iv.ai_alerts_item, AI_ALERT_HELP);
        appkit::menu_add(&alerts_menu, &iv.ai_alerts_item);
        // 설명 줄 (선택 불가, 회색)
        for line in [
            "    대상: Claude · Codex 의 5시간 / 주간 한도, Cursor 의 월 플랜 한도",
            "    한도마다 기준을 처음 넘을 때 1번 알림 · 한도가 리셋되면 다시 알림",
        ] {
            let info = appkit::new_info_item();
            appkit::set_attributed_title(
                &info,
                &appkit::attributed(&[(line, None)], &iv.styles.sub.font, &iv.styles.sub.color),
            );
            appkit::menu_add(&alerts_menu, &info);
        }
        for (i, (item, (title, _))) in iv.preset_items.iter().zip(notify::ALERT_PRESETS).enumerate() {
            action(item, &format!("    {title} 에서 알림"), sel!(selectAlertPreset:), i as isize);
            appkit::set_tooltip(item, AI_ALERT_HELP);
            appkit::menu_add(&alerts_menu, item);
        }
        appkit::menu_add(&alerts_menu, &appkit::separator());
        action(
            &iv.sys_alerts_item,
            &format!("CPU 고온 ({:.0}°C 이상 3분) · 배터리 부족 (20% · 10%)", notify::HOT_TEMP),
            sel!(toggleSystemAlerts:),
            0,
        );
        appkit::menu_add(&alerts_menu, &iv.sys_alerts_item);

        // 러너 모양 하위 메뉴
        let (runner_parent, runner_menu) = sub("러너 모양", "hare");
        for (item, (kind, title)) in iv.runner_items.iter().zip(RUNNER_MENU) {
            action(item, title, sel!(selectRunner:), kind as isize);
        }
        let open_folder = appkit::new_info_item();
        action(&open_folder, "사용자 이미지 폴더 열기…", sel!(openRunnerFolder:), 0);
        appkit::set_item_image(&open_folder, appkit::symbol("folder").as_deref());
        for item in &iv.runner_items {
            appkit::menu_add(&runner_menu, item);
        }
        appkit::menu_add(&runner_menu, &appkit::separator());
        appkit::menu_add(&runner_menu, &open_folder);
        // 메뉴 막대 표시 하위 메뉴
        let bar_parent = appkit::new_info_item();
        appkit::set_title(&bar_parent, "메뉴 막대 표시");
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
        for item in [&alerts_parent, &bar_parent, &runner_parent, &iv.login_item] {
            appkit::menu_add(&submenu, item);
        }
        appkit::set_submenu(&settings, &submenu);

        iv.items.build_menu(&iv.menu, &settings, &quit);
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
    }

    fn select_alert_preset(&self, tag: isize) {
        let Ok(idx) = usize::try_from(tag) else { return };
        if idx >= notify::ALERT_PRESETS.len() {
            return;
        }
        self.shared().alert_preset.store(idx, Ordering::Relaxed);
        appkit::defaults_set_int(KEY_ALERT_PRESET, idx as isize);
        self.refresh_alert_items();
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
                        appkit::show_alert(&app, "사용자 이미지를 불러오지 못했습니다.", &msg);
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
        for (item, (kind, _)) in iv.runner_items.iter().zip(RUNNER_MENU) {
            appkit::set_checked(item, kind == shown);
        }
        self.schedule_animation(0.1);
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
    }

    /// 켜진 지표가 있으면 상태 항목을 만들고, 없으면 없앤다.
    fn apply_bar_metrics(&self) {
        let iv = self.ivars();
        let (any, net) = {
            let on = iv.bar_on.borrow();
            (on.iter().any(|b| *b), BAR_METRICS.iter().zip(on.iter()).any(|(m, b)| *b && *m == BarMetric::Net))
        };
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
        let (menu_open, cpu, gpu, plugged) = {
            let s = self.shared().lock();
            (s.menu_open, s.cpu, s.gpu.device as f64, s.bat.as_ref().map_or(true, |b| b.plugged))
        };
        let screen_off = self.shared().screen_off.load(Ordering::Relaxed);
        let load = cpu.max(gpu);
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
        const LABEL: &str = "로그인 시 자동 실행";

        let status = appkit::login_item_status();
        if status == S::Unsupported {
            // macOS 12 이하
            appkit::set_hidden(item, true);
            return;
        }
        appkit::set_hidden(item, false);

        if !appkit::running_from_app_bundle() {
            appkit::set_title(item, &format!("{LABEL} (RunCat.app 으로 실행 시 사용 가능)"));
            appkit::set_checked(item, false);
            appkit::set_enabled(item, false);
            return;
        }
        appkit::set_enabled(item, true);
        appkit::set_checked(item, status == S::Enabled);
        let title = match (status, iv.login_item_error.get()) {
            (_, Some(err)) => format!("{LABEL} ({err})"),
            (S::RequiresApproval, None) => format!("{LABEL} (시스템 설정에서 허용 필요)"),
            _ => LABEL.to_string(),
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
            (false, true) => Some("등록 실패 — 앱을 /Applications 로 옮긴 뒤 다시 시도"),
            (false, false) => Some("해제 실패"),
        });
        if enable && ok && appkit::login_item_status() == S::RequiresApproval {
            appkit::open_login_items_settings();
        }
        self.refresh_login_item();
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
        if let Some(png) = graph::render_png(&snapshot.history) {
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
            [] => st.set_text(&it.fan, &st.title, format!("{}팬 없음", label("Fan"))),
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

        // Top CPU / Top MEM
        st.set_text(&it.top_cpu_hdr, &st.title, "Top CPU".into());
        st.set_text(&it.top_mem_hdr, &st.title, "Top MEM".into());
        for (i, item) in it.top_cpu.iter().enumerate() {
            match s.top.cpu.get(i) {
                Some((name, val)) => {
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
                Some((name, mb)) => {
                    let mb_str = thousands(mb.round().max(0.0) as u64);
                    st.set_text(item, &st.row, format!("  {}. {}{mb_str:>6} MB", i + 1, truncate_pad(name, 18, 19)));
                    appkit::set_hidden(item, false);
                }
                None => appkit::set_hidden(item, true),
            }
        }

        // Disk
        st.set(
            &it.disk,
            &st.title,
            &[n(format!("{}{}  ", label("Disk"), bar(s.disk.pct, 8))), (format!("{:.0}%", s.disk.pct), usage(s.disk.pct))],
        );
        st.set_text(&it.disk_sub, &st.sub, format!("  {:.1} GB / {:.1} GB 사용 중", s.disk.used_gb, s.disk.total_gb));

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
                    format!("  GPU  Renderer {}%  Tiler {}%  (시스템 전체)", s.gpu.renderer, s.gpu.tiler),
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
                st.set_text(&it.ol_model, &st.muted, "Ollama: 로드된 모델 없음".into());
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
                        title.push((format!("  (갱신 실패 · {} 값)", ago(u.fetched_at)), Tone::Warn));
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
                                ("  리셋됨 · 다음 조회 때 갱신".to_string(), Tone::Normal),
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
                                segs.push((format!("  · 이 속도면 {} 소진", ai::time::local_clock(eta)), Tone::Crit));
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
