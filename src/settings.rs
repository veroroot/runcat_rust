//! 설정 창 (⌘,). 메뉴의 "빠른 설정" 하위 메뉴와 같은 값을 한 화면에서 보여 준다.
//!
//! 컨트롤의 동작(action)은 메뉴 항목과 같은 컨트롤러 메서드를 쓴다. 값이 바뀌면
//! 컨트롤러가 `sync` 를 불러 창과 메뉴를 같은 상태로 맞춘다.

use objc2::runtime::AnyObject;
use objc2::sel;

use crate::appkit::{self, top_rect, Id, Rect};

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
}

/// 창을 만들 때 필요한 선택지 문구
pub struct Choices<'a> {
    pub runners: Vec<&'a str>,
    pub speeds: Vec<&'a str>,
    pub bar_metrics: Vec<String>,
    pub presets: Vec<&'a str>,
    pub sys_alert_title: String,
    pub hotkey_title: String,
}

pub struct SettingsWindow {
    window: Id,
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
            l.put(appkit::new_label(text, &header_font, &normal, appkit::ALIGN_LEFT, zero), LEFT, W - LEFT * 2.0, 18.0);
            l.advance(26.0);
        };
        let help = |l: &mut Layout, text: &str| {
            l.put(appkit::new_label(text, &help_font, &secondary, appkit::ALIGN_LEFT, zero), INDENT, W - INDENT - LEFT, 15.0);
            l.advance(18.0);
        };

        // 일반
        header(&mut l, "일반");
        let login = l.put(appkit::new_checkbox("로그인 시 자동 실행", target, sel!(toggleLoginItem:), 0, zero), INDENT, 360.0, 20.0);
        l.advance(24.0);
        let hotkey = l.put(appkit::new_checkbox(&c.hotkey_title, target, sel!(toggleHotkey:), 0, zero), INDENT, 360.0, 20.0);
        l.advance(24.0);
        let dashboard = l.put(
            appkit::new_checkbox("대시보드 카드로 보기 (끄면 글자 메뉴)", target, sel!(toggleDashboard:), 0, zero),
            INDENT,
            360.0,
            20.0,
        );
        l.advance(34.0);

        // 러너
        header(&mut l, "러너");
        l.put(appkit::new_label("모양", &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT, LABEL_W, 20.0);
        let runner = l.put(appkit::new_popup(&c.runners, target, sel!(settingsRunner:), zero), INDENT + LABEL_W, 180.0, 26.0);
        l.advance(30.0);
        l.put(appkit::new_label("달리는 속도 기준", &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT, LABEL_W, 20.0);
        let speed = l.put(appkit::new_popup(&c.speeds, target, sel!(settingsSpeed:), zero), INDENT + LABEL_W, 240.0, 26.0);
        l.advance(32.0);
        let status_color = l.put(
            appkit::new_checkbox("상태 색 표시 (경고 시 주황 · 빨강)", target, sel!(toggleStatusColor:), 0, zero),
            INDENT,
            360.0,
            20.0,
        );
        l.advance(24.0);
        help(&mut l, "빨강: AI 한도 95% · CPU 100°C 이상 · 배터리 10% 이하 / 주황: 80% · 90°C · 20%");
        l.put(appkit::new_button("사용자 이미지 폴더 열기…", target, sel!(openRunnerFolder:), zero), INDENT - 6.0, 200.0, 28.0);
        l.advance(42.0);

        // 메뉴 막대 표시 (2열)
        header(&mut l, "메뉴 막대 표시");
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
        header(&mut l, "알림");
        let ai_alerts = l.put(
            appkit::new_checkbox("AI 사용량 경고 (한도 사용률이 기준 이상일 때)", target, sel!(toggleAiAlerts:), 0, zero),
            INDENT,
            380.0,
            20.0,
        );
        l.advance(26.0);
        l.put(appkit::new_label("기준", &label_font, &normal, appkit::ALIGN_LEFT, zero), INDENT + 20.0, LABEL_W - 20.0, 20.0);
        let preset = l.put(appkit::new_popup(&c.presets, target, sel!(settingsPreset:), zero), INDENT + LABEL_W, 200.0, 26.0);
        l.advance(30.0);
        help(&mut l, "대상: Claude · Codex 5시간 / 주간 한도, Cursor 월 플랜 한도");
        help(&mut l, "한도마다 기준을 처음 넘을 때 1번, 한도가 리셋되면 다시 알림. 알림을 누르면 사용량 페이지가 열립니다.");
        l.advance(4.0);
        let sys_alerts =
            l.put(appkit::new_checkbox(&c.sys_alert_title, target, sel!(toggleSystemAlerts:), 0, zero), INDENT, 380.0, 20.0);
        l.advance(36.0);

        // 창을 만들고 위에서부터 배치
        let height = l.top;
        let window = appkit::new_window("RunCat 설정", W, height);
        let content = appkit::window_content_view(&window);
        for (view, x, top, w, h) in &l.items {
            appkit::set_view_frame(view, top_rect(height, *x, *top, *w, *h));
            appkit::add_subview(&content, view);
        }

        Self { window, login, hotkey, dashboard, runner, speed, status_color, bars, ai_alerts, preset, sys_alerts }
    }

    pub fn show(&self) {
        let app = appkit::shared_app();
        appkit::show_window(&app, &self.window);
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
    }
}
