//! 설정 창 (⌘,). 문구는 i18n 으로 한국어 / 영어. 메뉴의 "빠른 설정" 하위 메뉴와 같은 값을 한 화면에서 보여 준다.
//!
//! 컨트롤의 동작(action)은 메뉴 항목과 같은 컨트롤러 메서드를 쓴다. 값이 바뀌면
//! 컨트롤러가 `sync` 를 불러 창과 메뉴를 같은 상태로 맞춘다.

use objc2::runtime::{AnyObject, Sel};
use objc2::sel;

use crate::appkit::{self, top_rect, Id, Rect};
use crate::state::TaskStatus;

/// 창에 보여 줄 현재 설정 값
pub struct Values {
    pub login_available: bool,
    pub login_on: bool,
    pub hotkey_on: bool,
    pub dashboard_on: bool,
    /// RUNNER 메뉴 순서 기준 번호
    pub runner_index: usize,
    pub speed_index: usize,
    pub status_color_on: bool,
    pub bar_on: Vec<bool>,
    pub ai_alerts_on: bool,
    pub preset_index: usize,
    pub sys_alerts_on: bool,
    pub claude_desktop_on: bool,
    pub update_check_on: bool,
    pub language_index: usize,
}

/// 창을 만들 때 필요한 선택지 문구
pub struct Choices<'a> {
    pub runners: Vec<&'a str>,
    pub speeds: Vec<&'a str>,
    pub bar_metrics: Vec<String>,
    pub presets: Vec<String>,
    pub sys_alert_title: String,
    pub hotkey_title: String,
}

/// 언어 선택지: (저장값, 표시 이름). None = 시스템 설정 따름
pub const LANGUAGES: [(Option<&str>, &str); 3] = [(None, "자동 / Auto"), (Some("ko"), "한국어"), (Some("en"), "English")];

pub struct SettingsWindow {
    window: Id,
    language: Id,
    login: Id,
    hotkey: Id,
    dashboard: Id,
    runner: Id,
    speed: Id,
    status_color: Id,
    bars: Vec<Id>,
    ai_alerts: Id,
    preset: Id,
    sys_alerts: Id,
    claude_desktop: Id,
    update_check: Id,
    update_status: Id,
    notify_status: Id,
}

const W: f64 = 460.0;
const LEFT: f64 = 24.0;
const INDENT: f64 = 40.0;
const LABEL_W: f64 = 130.0;

/// 위에서부터 차례로 쌓는 간단한 배치 도우미
struct Layout {
    items: Vec<(Id, f64, f64, f64, f64)>, // (뷰, x, top, w, h)
    top: f64,
}

impl Layout {
    fn put(&mut self, view: Id, x: f64, w: f64, h: f64) -> Id {
        self.items.push((view.clone(), x, self.top, w, h));
        view
    }
    fn advance(&mut self, dy: f64) {
        self.top += dy;
    }
}

impl SettingsWindow {
    pub fn new(target: &AnyObject, c: &Choices) -> Self {
        let header_font = appkit::system_font(13.0, true);
        let label_font = appkit::system_font(13.0, false);
        let help_font = appkit::system_font(11.0, false);
        let normal = appkit::label_color();
        let secondary = appkit::secondary_label_color();
        let zero = Rect::default();

        let mut l = Layout { items: Vec::new(), top: 18.0 };
        let header = |l: &mut Layout, text: &str| {
            l.put(appkit::new_label(text, &header_font, &normal, appkit::ALIGN_LEFT, zero), LEFT, 200.0, 18.0);
            l.advance(26.0);
        };
        // 같은 줄 오른쪽 끝에 두는 버튼 (창 높이가 늘지 않게). 자리는 다음 advance 전의 줄.
        let right_button = |l: &mut Layout, text: &str, action: Sel, w: f64, dy: f64| {
            l.items.push((appkit::new_button(text, target, action, zero), W - LEFT + 6.0 - w, l.top + dy, w, 28.0));
        };
        let help = |l: &mut Layout, text: &str| {
            l.put(appkit::new_label(text, &help_font, &secondary, appkit::ALIGN_LEFT, zero), INDENT, W - INDENT - LEFT, 15.0);
            l.advance(18.0);
        };

        // 일반
        header(&mut l, crate::i18n::t("일반", "General"));
        let login = l.put(appkit::new_checkbox(crate::i18n::t("로그인 시 자동 실행", "Launch at login"), target, sel!(toggleLoginItem:), 0, zero), INDENT, 360.0, 20.0);
        l.advance(24.0);
        let hotkey = l.put(appkit::new_checkbox(&c.hotkey_title, target, sel!(toggleHotkey:), 0, zero), INDENT, 360.0, 20.0);
        l.advance(24.0);
        let dashboard = l.put(
            appkit::new_checkbox(crate::i18n::t("대시보드 카드로 보기 (끄면 글자 메뉴)", "Show dashboard card (off: text menu)"), target, sel!(toggleDashboard:), 0, zero),
            INDENT,
            360.0,
            20.0,
        );
        l.advance(24.0);
        let update_check = l.put(
            appkit::new_checkbox(crate::i18n::t("새 버전 확인 (하루 1번, GitHub 릴리스)", "Check for updates daily (GitHub)"), target, sel!(toggleUpdateCheck:), 0, zero),
            INDENT,
            290.0,
            20.0,
        );
        right_button(&mut l, crate::i18n::t("지금 확인", "Check Now"), sel!(checkUpdateNow:), 100.0, -4.0);
        l.advance(24.0);
        let update_status = l.put(appkit::new_label("", &help_font, &secondary, appkit::ALIGN_LEFT, zero), INDENT, W - INDENT - LEFT, 15.0);
        l.advance(22.0);
        l.put(appkit::new_label("언어 / Language", &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT, LABEL_W, 20.0);
        let language = l.put(
            appkit::new_popup(&LANGUAGES.map(|x| x.1), target, sel!(settingsLanguage:), zero),
            INDENT + LABEL_W,
            180.0,
            26.0,
        );
        l.advance(36.0);

        // 러너
        right_button(&mut l, crate::i18n::t("사용자 이미지 폴더 열기…", "Open Custom Images Folder…"), sel!(openRunnerFolder:), 200.0, -5.0);
        header(&mut l, crate::i18n::t("러너", "Runner"));
        l.put(appkit::new_label(crate::i18n::t("모양", "Shape"), &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT, LABEL_W, 20.0);
        let runner = l.put(appkit::new_popup(&c.runners, target, sel!(settingsRunner:), zero), INDENT + LABEL_W, 180.0, 26.0);
        l.advance(30.0);
        l.put(appkit::new_label(crate::i18n::t("달리는 속도 기준", "Speed follows"), &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT, LABEL_W, 20.0);
        let speed = l.put(appkit::new_popup(&c.speeds, target, sel!(settingsSpeed:), zero), INDENT + LABEL_W, 240.0, 26.0);
        l.advance(32.0);
        let status_color = l.put(
            appkit::new_checkbox(crate::i18n::t("상태 색 표시 (경고 시 주황 · 빨강)", "Status color (orange / red on warnings)"), target, sel!(toggleStatusColor:), 0, zero),
            INDENT,
            360.0,
            20.0,
        );
        l.advance(24.0);
        help(&mut l, crate::i18n::t("빨강: AI 한도 95% · CPU 100°C 이상 · 배터리 10% 이하 / 주황: 80% · 90°C · 20%", "Red: AI limit 95% · CPU 100°C+ · battery 10% or less / Orange: 80% · 90°C · 20%"));
        l.advance(12.0);

        // 메뉴 막대 표시 (2열)
        header(&mut l, crate::i18n::t("메뉴 막대 표시", "Menu Bar Display"));
        let mut bars = Vec::new();
        let col_w = (W - INDENT - LEFT) / 2.0;
        for (i, title) in c.bar_metrics.iter().enumerate() {
            let x = if i % 2 == 0 { INDENT } else { INDENT + col_w };
            let b = l.put(appkit::new_checkbox(title, target, sel!(toggleBarMetric:), i as isize, zero), x, col_w - 4.0, 20.0);
            bars.push(b);
            if i % 2 == 1 || i + 1 == c.bar_metrics.len() {
                l.advance(24.0);
            }
        }
        l.advance(10.0);

        // 알림
        right_button(&mut l, crate::i18n::t("테스트 알림 보내기", "Send Test Notification"), sel!(sendTestAlert:), 180.0, -5.0);
        header(&mut l, crate::i18n::t("알림", "Notifications"));
        let ai_alerts = l.put(
            appkit::new_checkbox(crate::i18n::t("AI 사용량 경고 (한도 사용률이 기준 이상일 때)", "AI usage alerts (when a limit reaches the threshold)"), target, sel!(toggleAiAlerts:), 0, zero),
            INDENT,
            380.0,
            20.0,
        );
        l.advance(26.0);
        l.put(appkit::new_label(crate::i18n::t("기준", "Threshold"), &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT + 20.0, LABEL_W - 20.0, 20.0);
        let preset = l.put(appkit::new_popup(&c.presets.iter().map(String::as_str).collect::<Vec<_>>(), target, sel!(settingsPreset:), zero), INDENT + LABEL_W, 200.0, 26.0);
        l.advance(30.0);
        help(&mut l, crate::i18n::t("대상: Claude · Codex 5시간 / 주간 한도, Cursor 월 플랜 한도", "Limits: Claude · Codex 5-hour / weekly, Cursor monthly plan"));
        help(&mut l, crate::i18n::t("한도마다 기준을 처음 넘을 때 1번, 한도가 리셋되면 다시 알림. 알림을 누르면 사용량 페이지가 열립니다.", "Once per threshold per limit, again after it resets. Click an alert to open the usage page."));
        l.advance(4.0);
        let sys_alerts =
            l.put(appkit::new_checkbox(&c.sys_alert_title, target, sel!(toggleSystemAlerts:), 0, zero), INDENT, 380.0, 20.0);
        l.advance(23.0);
        let notify_status = l.put(appkit::new_label("", &help_font, &secondary, appkit::ALIGN_LEFT, zero), INDENT, W - INDENT - LEFT, 15.0);
        l.advance(28.0);

        // Claude Desktop (기본 꺼짐)
        header(&mut l, "Claude Desktop");
        let claude_desktop = l.put(
            appkit::new_checkbox(crate::i18n::t("Claude Desktop 사용량도 표시", "Also show Claude Desktop usage"), target, sel!(toggleClaudeDesktop:), 0, zero),
            INDENT,
            380.0,
            20.0,
        );
        l.advance(26.0);
        help(&mut l, crate::i18n::t("Claude Code 와 다른 계정을 Desktop 에서 쓸 때 사용량을 따로 보여 줍니다.", "Shows Desktop usage separately when it uses a different account than Claude Code."));
        help(&mut l, crate::i18n::t("읽기만 하며 갱신하지 않습니다. 같은 계정이면 Claude 줄만 보입니다.", "Read-only; never refreshed. Same account: only the Claude row is shown."));
        help(&mut l, crate::i18n::t("처음 켜면 키체인 \"Claude Safe Storage\" 접근을 묻습니다 (항상 허용 권장).", "First time: macOS asks for the \"Claude Safe Storage\" keychain item (Always Allow)."));
        l.advance(18.0);

        // 아래쪽: 버전 · 원본 프로젝트 (stchun 님의 runcat_python). 버튼은 오른쪽, 버전은 버튼 높이 가운데에 맞춘다.
        l.put(
            appkit::new_button(crate::common::pick(crate::common::ORIGINAL_CREDIT_KO, crate::common::ORIGINAL_CREDIT_EN), target, sel!(openOriginalProject:), zero),
            W - LEFT - 274.0,
            280.0,
            28.0,
        );
        l.advance(7.0);
        l.put(
            appkit::new_label(&format!("TrayPaws {}", env!("CARGO_PKG_VERSION")), &help_font, &secondary, appkit::ALIGN_LEFT, zero),
            LEFT,
            120.0,
            15.0,
        );
        l.advance(33.0);

        // 창을 만들고 위에서부터 배치
        let height = l.top;
        let window = appkit::new_window(crate::i18n::t("TrayPaws 설정", "TrayPaws Settings"), W, height);
        let content = appkit::window_content_view(&window);
        for (view, x, top, w, h) in &l.items {
            appkit::set_view_frame(view, top_rect(height, *x, *top, *w, *h));
            appkit::add_subview(&content, view);
        }

        Self { window, language, login, hotkey, dashboard, runner, speed, status_color, bars, ai_alerts, preset, sys_alerts, claude_desktop, update_check, update_status, notify_status }
    }

    pub fn show(&self) {
        let app = appkit::shared_app();
        appkit::show_window(&app, &self.window);
    }

    pub fn is_visible(&self) -> bool {
        appkit::window_visible(&self.window)
    }

    /// 업데이트 확인 · 알림 전송 결과 문구. 실패는 주황으로 보여 준다.
    pub fn show_status(&self, update: &TaskStatus, notify: &TaskStatus) {
        for (label, status) in [(&self.update_status, update), (&self.notify_status, notify)] {
            let (text, failed) = status.text();
            appkit::set_label_text(label, text);
            let color = if failed { appkit::system_orange() } else { appkit::secondary_label_color() };
            appkit::set_label_color(label, &color);
        }
    }

    /// 컨트롤을 현재 설정 값에 맞춘다.
    pub fn sync(&self, v: &Values) {
        appkit::set_control_on(&self.login, v.login_on);
        appkit::set_control_enabled(&self.login, v.login_available);
        appkit::set_control_on(&self.hotkey, v.hotkey_on);
        appkit::set_control_on(&self.dashboard, v.dashboard_on);
        appkit::popup_select(&self.runner, v.runner_index as isize);
        appkit::popup_select(&self.speed, v.speed_index as isize);
        appkit::set_control_on(&self.status_color, v.status_color_on);
        for (b, on) in self.bars.iter().zip(&v.bar_on) {
            appkit::set_control_on(b, *on);
        }
        appkit::set_control_on(&self.ai_alerts, v.ai_alerts_on);
        appkit::popup_select(&self.preset, v.preset_index as isize);
        appkit::set_control_enabled(&self.preset, v.ai_alerts_on);
        appkit::set_control_on(&self.sys_alerts, v.sys_alerts_on);
        appkit::set_control_on(&self.claude_desktop, v.claude_desktop_on);
        appkit::set_control_on(&self.update_check, v.update_check_on);
        appkit::popup_select(&self.language, v.language_index as isize);
    }
}
