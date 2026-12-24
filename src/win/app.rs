//! 트레이 아이콘 · 메뉴 · 애니메이션 (메인 스레드).
//!
//! - 아이콘: 부하에 따라 빨리 달리는 러너. 작업 표시줄 테마(밝음/어두움)와 상태 색을 따른다.
//! - 왼쪽 클릭(또는 단축키): 대시보드 창 (`ui.rs`). 오른쪽 클릭: 메뉴 (지표, 상위 프로세스, AI 사용량, 빠른 설정).
//! - 메뉴는 열려 있는 동안 Windows 가 그리므로 내용은 닫혀 있을 때 1초마다 갱신해 둔다.
//!   메뉴 줄 구성이 바뀔 때(AI 서비스 로그인 등)만 지표 부분을 다시 끼워 넣는다.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT, WM_HOTKEY,
    WM_QUIT,
};

use super::ui::{saved_runner, speed_source, Page, UiHandle, LANGUAGES};
use super::{icons, prefs, sys};
use crate::ai::{self, time};
use crate::common::*;
use crate::format::{animation_interval, bar, rate};
use crate::i18n::t;
use crate::notify;
use crate::state::{AiStatus, Shared, State};

/// 메뉴 · 툴팁 갱신 주기
const REFRESH: Duration = Duration::from_secs(1);
/// 작업 표시줄 테마 확인 주기
const THEME_CHECK: Duration = Duration::from_secs(10);
const BAR_W: usize = 10;

/// 메뉴 · 대시보드 · 설정 창에서 오는 동작 (모두 메인 스레드에서 처리)
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    Runner(usize),
    Speed(usize),
    StatusColor,
    AiAlerts,
    Preset(usize),
    SysAlerts,
    ClaudeDesktop,
    UpdateCheck,
    /// 새 버전 릴리스 페이지 열기
    Update,
    Sleep(usize),
    Autostart,
    Hotkey,
    Language(usize),
    Dashboard,
    Settings,
    CustomFolder,
    Copy,
    TaskManager,
    OpenUrl(&'static str),
    Quit,
}

/// 앱이 끝나는 방식
pub enum Exit {
    Quit,
    /// 언어를 바꿔 다시 시작
    Relaunch,
}

/// 메뉴 위쪽 지표 부분의 한 줄
struct Row {
    text: String,
    action: Option<Action>,
    sep: bool,
}

impl Row {
    fn text(text: String) -> Self {
        Self { text, action: None, sep: false }
    }
    fn action(text: String, action: Action) -> Self {
        Self { text, action: Some(action), sep: false }
    }
    fn sep() -> Self {
        Self { text: String::new(), action: None, sep: true }
    }
}

enum Entry {
    Item(MenuItem),
    Sep(PredefinedMenuItem),
}

impl Entry {
    fn as_item(&self) -> &dyn IsMenuItem {
        match self {
            Entry::Item(i) => i,
            Entry::Sep(s) => s,
        }
    }
}

struct SettingsItems {
    runner: Vec<(usize, CheckMenuItem)>,
    speed: Vec<(usize, CheckMenuItem)>,
    status_color: CheckMenuItem,
    ai_alerts: CheckMenuItem,
    presets: Vec<CheckMenuItem>,
    sys_alerts: CheckMenuItem,
    claude_desktop: CheckMenuItem,
    update_check: CheckMenuItem,
    sleep: Vec<CheckMenuItem>,
    autostart: CheckMenuItem,
    hotkey: CheckMenuItem,
    language: Vec<CheckMenuItem>,
}

pub struct App {
    shared: Arc<Shared>,
    tray: TrayIcon,
    menu: Menu,
    entries: Vec<Entry>,
    /// 지금 보이는 글자 (muda 의 text() 는 탭 앞부분만 돌려주므로 따로 기억한다)
    texts: Vec<String>,
    /// 지표 부분의 줄 구성 (구분선 여부, 동작) — 바뀌면 다시 끼워 넣는다
    layout: Vec<(bool, Option<Action>)>,
    actions: HashMap<MenuId, Action>,
    settings: SettingsItems,

    frames: Vec<Pixmap>,
    /// 지금 크기 · 색으로 만든 프레임 아이콘. 복제해도 같은 HICON 을 공유하므로 프레임마다 새로 만들지 않는다.
    icons: Vec<Icon>,
    icon_key: Option<(u32, (u8, u8, u8))>,
    frame: usize,
    light_taskbar: bool,
    theme_checked: Instant,

    /// 잠자기 방지: None = 끔, Some(None) = 계속, Some(Some(t)) = t 까지
    sleep_until: Option<Option<Instant>>,
    exit: Option<Exit>,

    ui: UiHandle,
    ui_actions: Receiver<Action>,
    hotkey: bool,
}

/// 저장된 알림 설정을 공유 상태에 반영한다. 백그라운드 스레드가 첫 결과를 내기 전에 호출.
pub fn load_alert_settings(shared: &Shared) {
    shared.ai_alerts.store(prefs::get_bool(KEY_AI_ALERTS, true), Ordering::Relaxed);
    let preset = usize::try_from(prefs::get_int(KEY_ALERT_PRESET).unwrap_or(0)).unwrap_or(0);
    shared.alert_preset.store(preset.min(notify::ALERT_PRESETS.len() - 1), Ordering::Relaxed);
    shared.sys_alerts.store(prefs::get_bool(KEY_SYS_ALERTS, true), Ordering::Relaxed);
    shared.claude_desktop.store(prefs::get_bool(KEY_CLAUDE_DESKTOP, false), Ordering::Relaxed);
    shared.update_check.store(prefs::get_bool(KEY_UPDATE_CHECK, true), Ordering::Relaxed);
}

/// 메뉴 글자에서 '&' 는 밑줄(단축 글자) 표시이므로 그대로 보이게 바꾼다.
fn esc(s: &str) -> String {
    s.replace('&', "&&")
}

/// 러너 프레임. 사용자 이미지를 읽지 못하면 이유와 함께 강아지(기본)를 돌려준다.
fn runner_frames(kind: usize) -> (Vec<Pixmap>, Option<String>) {
    let pngs: &[&[u8]] = match kind {
        RUNNER_RABBIT => &RABBIT_PNGS,
        RUNNER_TURTLE => &TURTLE_PNGS,
        RUNNER_PAW => &PAW_PNGS,
        RUNNER_CUSTOM => match load_custom_pngs(|b| Pixmap::decode_png(b).ok()) {
            Ok(frames) => return (frames, None),
            Err(e) => return (icons::decode(&DOG_PNGS), Some(e)),
        },
        _ => &DOG_PNGS,
    };
    (icons::decode(pngs), None)
}

impl App {
    pub fn new(shared: Arc<Shared>) -> Result<Self, String> {
        let menu = Menu::new();
        let mut actions = HashMap::new();
        let check = |actions: &mut HashMap<MenuId, Action>, text: &str, action: Action| {
            let item = CheckMenuItem::new(text, true, false, None);
            actions.insert(item.id().clone(), action);
            item
        };
        let plain = |actions: &mut HashMap<MenuId, Action>, text: &str, action: Action| {
            let item = MenuItem::new(text, true, None);
            actions.insert(item.id().clone(), action);
            item
        };
        let err = |e: tray_icon::menu::Error| e.to_string();

        // 빠른 설정
        let runner: Vec<(usize, CheckMenuItem)> = RUNNER_MENU
            .iter()
            .map(|&(kind, ko, en)| (kind, check(&mut actions, pick(ko, en), Action::Runner(kind))))
            .collect();
        let custom_folder =
            plain(&mut actions, t("사용자 이미지 폴더 열기…", "Open Custom Images Folder…"), Action::CustomFolder);
        let speed: Vec<(usize, CheckMenuItem)> = SPEED_SOURCES
            .iter()
            .enumerate()
            .map(|(i, &(ko, en))| (i, check(&mut actions, pick(ko, en), Action::Speed(i))))
            .collect();
        let status_color =
            check(&mut actions, t("상태 색 표시 (경고 시 주황 · 빨강)", "Status color (orange / red on warnings)"), Action::StatusColor);
        let ai_alerts = check(
            &mut actions,
            t("AI 사용량 경고 (한도 사용률이 기준 이상일 때)", "AI usage alerts (when a limit reaches the threshold)"),
            Action::AiAlerts,
        );
        let presets: Vec<CheckMenuItem> = (0..notify::ALERT_PRESETS.len())
            .map(|i| {
                let title = crate::tr!("{} 에서 알림", "Alert at {}", notify::preset_label(i));
                check(&mut actions, &title, Action::Preset(i))
            })
            .collect();
        let sys_alerts = check(&mut actions, t("배터리 부족 알림 (20% · 10%)", "Low battery alerts (20% · 10%)"), Action::SysAlerts);
        let claude_desktop = check(
            &mut actions,
            t("Claude Desktop 사용량도 표시", "Also show Claude Desktop usage"),
            Action::ClaudeDesktop,
        );
        let sleep: Vec<CheckMenuItem> = SLEEP_OPTIONS
            .iter()
            .enumerate()
            .map(|(i, &(ko, en, _))| check(&mut actions, pick(ko, en), Action::Sleep(i)))
            .collect();
        let autostart = check(&mut actions, t("Windows 시작 시 자동 실행", "Launch at Windows startup"), Action::Autostart);
        let hotkey_title = crate::tr!("단축키 {} 로 대시보드 열기", "Open Dashboard with {}", sys::HOTKEY_LABEL);
        let hotkey = check(&mut actions, &hotkey_title, Action::Hotkey);
        let update_check = check(&mut actions, t("새 버전 확인 (하루 1번)", "Check for updates (daily)"), Action::UpdateCheck);
        let language: Vec<CheckMenuItem> =
            LANGUAGES.iter().enumerate().map(|(i, l)| check(&mut actions, l.1, Action::Language(i))).collect();

        let runner_menu = Submenu::new(t("러너 모양", "Runner"), true);
        for (_, item) in &runner {
            runner_menu.append(item).map_err(err)?;
        }
        runner_menu.append_items(&[&PredefinedMenuItem::separator(), &custom_folder]).map_err(err)?;
        let speed_menu = Submenu::new(t("달리는 속도 기준", "Speed Follows"), true);
        for (_, item) in &speed {
            speed_menu.append(item).map_err(err)?;
        }
        let preset_menu = Submenu::new(t("경고 기준", "Alert Threshold"), true);
        for item in &presets {
            preset_menu.append(item).map_err(err)?;
        }
        let alerts_menu = Submenu::new(t("알림", "Notifications"), true);
        alerts_menu.append_items(&[&ai_alerts, &preset_menu, &PredefinedMenuItem::separator(), &sys_alerts]).map_err(err)?;
        let sleep_menu = Submenu::new(t("잠자기 방지", "Prevent Sleep"), true);
        for item in &sleep {
            sleep_menu.append(item).map_err(err)?;
        }
        let language_menu = Submenu::new("언어 / Language", true);
        for item in &language {
            language_menu.append(item).map_err(err)?;
        }
        let settings_menu = Submenu::new(t("빠른 설정", "Quick Settings"), true);
        settings_menu
            .append_items(&[
                &runner_menu,
                &speed_menu,
                &status_color,
                &PredefinedMenuItem::separator(),
                &alerts_menu,
                &claude_desktop,
                &PredefinedMenuItem::separator(),
                &autostart,
                &hotkey,
                &update_check,
                &language_menu,
            ])
            .map_err(err)?;

        let dashboard = plain(&mut actions, t("대시보드 열기", "Open Dashboard"), Action::Dashboard);
        let settings = plain(&mut actions, t("설정…", "Settings…"), Action::Settings);
        let copy = plain(&mut actions, t("상태 요약 복사", "Copy Status Summary"), Action::Copy);
        let taskmgr = plain(&mut actions, t("작업 관리자 열기", "Open Task Manager"), Action::TaskManager);
        let quit = plain(&mut actions, t("TrayPaws 종료", "Quit TrayPaws"), Action::Quit);
        menu.append_items(&[
            &dashboard,
            &settings,
            &PredefinedMenuItem::separator(),
            &sleep_menu,
            &settings_menu,
            &PredefinedMenuItem::separator(),
            &copy,
            &taskmgr,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(err)?;

        // 사용자 이미지를 못 읽으면 강아지로 시작한다 (알림은 고를 때만).
        let (frames, _) = runner_frames(saved_runner());
        let size = sys::tray_icon_px();
        let light = sys::taskbar_is_light();
        let first = frames
            .first()
            .and_then(|f| icons::render(f, size, base_color(light)))
            .ok_or("runner image")?;
        let icon = Icon::from_rgba(first.rgba, size, size).map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            // 왼쪽 클릭은 대시보드, 오른쪽 클릭은 메뉴
            .with_menu_on_left_click(false)
            .with_tooltip("TrayPaws")
            .with_icon(icon)
            .build()
            .map_err(|e| e.to_string())?;

        let (tx, ui_actions) = mpsc::channel();
        let ui = UiHandle::start(shared.clone(), tx, sys::current_thread_id());
        let mut app = Self {
            shared,
            tray,
            menu,
            entries: Vec::new(),
            texts: Vec::new(),
            layout: Vec::new(),
            actions,
            settings: SettingsItems {
                runner,
                speed,
                status_color,
                ai_alerts,
                presets,
                sys_alerts,
                claude_desktop,
                update_check,
                sleep,
                autostart,
                hotkey,
                language,
            },
            frames,
            icons: Vec::new(),
            icon_key: None,
            frame: 0,
            light_taskbar: light,
            theme_checked: Instant::now(),
            sleep_until: None,
            exit: None,
            ui,
            ui_actions,
            hotkey: false,
        };
        if prefs::get_bool(KEY_HOTKEY, false) {
            app.hotkey = sys::register_hotkey();
        }
        app.sync_settings();
        app.refresh();
        Ok(app)
    }

    /// 메시지 루프. 메뉴 · 트레이 이벤트를 처리하고 다음 프레임 · 갱신 시각까지 기다린다.
    pub fn run(mut self) -> Exit {
        let mut next_frame = Instant::now();
        let mut next_refresh = Instant::now() + REFRESH;
        loop {
            // SAFETY: MSG 는 지역 변수, 이 스레드의 메시지만 처리한다.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        return Exit::Quit;
                    }
                    if msg.message == WM_HOTKEY && msg.wParam == sys::HOTKEY_ID as usize {
                        self.ui.open(Page::Dashboard, None);
                        continue;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if let Some(action) = self.actions.get(&event.id).cloned() {
                    self.handle(action);
                }
            }
            while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    position,
                    ..
                } = event
                {
                    self.ui.open(Page::Dashboard, Some((position.x, position.y)));
                }
            }
            while let Ok(action) = self.ui_actions.try_recv() {
                self.handle(action);
            }
            if let Some(exit) = self.exit.take() {
                return exit;
            }

            let now = Instant::now();
            if now >= next_refresh {
                self.refresh();
                next_refresh = now + REFRESH;
            }
            if now >= next_frame {
                next_frame = now + Duration::from_secs_f64(self.animate());
            }
            let wait = next_frame.min(next_refresh).saturating_duration_since(Instant::now());
            unsafe {
                MsgWaitForMultipleObjects(0, std::ptr::null(), 0, wait.as_millis().clamp(1, 1000) as u32, QS_ALLINPUT);
            }
        }
    }

    // ── 애니메이션 ──────────────────────────────────────────────────────

    /// 다음 프레임을 보여 주고 다음 프레임까지의 간격(초)을 돌려준다.
    fn animate(&mut self) -> f64 {
        let (load, plugged, tint) = {
            let s = self.shared.lock();
            let gpu = s.gpu.device as f64;
            let load = match speed_source() {
                1 => s.cpu,
                2 => gpu,
                3 => ai_peak_all(&s).unwrap_or(0.0),
                _ => s.cpu.max(gpu),
            };
            let tint = if prefs::get_bool(KEY_STATUS_COLOR, true) { status_tint(&s) } else { None };
            (load, s.bat.as_ref().map_or(true, |b| b.plugged), tint)
        };
        let color = tint.map_or(base_color(self.light_taskbar), |(r, g, b)| {
            ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
        });
        let size = sys::tray_icon_px();
        if self.icon_key != Some((size, color)) {
            self.icons = self
                .frames
                .iter()
                .filter_map(|f| icons::render(f, size, color))
                .filter_map(|img| Icon::from_rgba(img.rgba, img.size, img.size).ok())
                .collect();
            self.icon_key = Some((size, color));
        }
        if !self.icons.is_empty() {
            self.frame = (self.frame + 1) % self.icons.len();
            let _ = self.tray.set_icon(Some(self.icons[self.frame].clone()));
        }
        // 배터리 사용 중 + 저부하면 1.5배 느리게
        animation_interval(load) * if !plugged && load < 20.0 { 1.5 } else { 1.0 }
    }

    fn set_runner(&mut self, kind: usize) {
        let (frames, error) = runner_frames(kind);
        if let Some(e) = error {
            sys::message_box(&e, "TrayPaws");
            // 사용자 이미지를 읽지 못하면 강아지로 되돌린다.
            prefs::set_int(KEY_RUNNER, RUNNER_DEFAULT as i64);
        } else {
            prefs::set_int(KEY_RUNNER, kind as i64);
        }
        self.frames = frames;
        self.icon_key = None;
        self.frame = 0;
    }

    // ── 1초마다: 툴팁 · 메뉴 지표 · 테마 · 잠자기 방지 만료 ───────────────

    fn refresh(&mut self) {
        if self.theme_checked.elapsed() >= THEME_CHECK {
            self.theme_checked = Instant::now();
            let light = sys::taskbar_is_light();
            if light != self.light_taskbar {
                self.light_taskbar = light;
                self.icon_key = None;
            }
        }
        if let Some(Some(until)) = self.sleep_until {
            if Instant::now() >= until {
                self.set_sleep(0);
            }
        }

        let s: State = self.shared.lock().clone();
        let _ = self.tray.set_tooltip(Some(tooltip(&s)));
        let rows = build_rows(&s);
        let layout: Vec<(bool, Option<Action>)> = rows.iter().map(|r| (r.sep, r.action.clone())).collect();
        if layout != self.layout {
            self.rebuild(&rows);
            self.layout = layout;
        } else {
            for ((entry, row), shown) in self.entries.iter().zip(&rows).zip(self.texts.iter_mut()) {
                if let Entry::Item(item) = entry {
                    if *shown != row.text {
                        item.set_text(&row.text);
                        shown.clone_from(&row.text);
                    }
                }
            }
        }
    }

    /// 지표 부분을 빼고 새 줄로 다시 끼워 넣는다 (빠른 설정 등 아래쪽은 그대로).
    fn rebuild(&mut self, rows: &[Row]) {
        for entry in self.entries.drain(..) {
            let _ = self.menu.remove(entry.as_item());
            if let Entry::Item(item) = &entry {
                self.actions.remove(item.id());
            }
        }
        for (pos, row) in rows.iter().enumerate() {
            let entry = if row.sep {
                Entry::Sep(PredefinedMenuItem::separator())
            } else {
                let item = MenuItem::new(&row.text, true, None);
                if let Some(a) = &row.action {
                    self.actions.insert(item.id().clone(), a.clone());
                }
                Entry::Item(item)
            };
            let _ = self.menu.insert(entry.as_item(), pos);
            self.entries.push(entry);
        }
        self.texts = rows.iter().map(|r| r.text.clone()).collect();
    }

    // ── 메뉴 동작 ───────────────────────────────────────────────────────

    fn handle(&mut self, action: Action) {
        match action {
            Action::Runner(kind) => self.set_runner(kind),
            Action::Speed(i) => prefs::set_int(KEY_SPEED_SOURCE, i as i64),
            Action::StatusColor => {
                prefs::set_bool(KEY_STATUS_COLOR, !prefs::get_bool(KEY_STATUS_COLOR, true));
                self.icon_key = None;
            }
            Action::AiAlerts => {
                let on = !self.shared.ai_alerts.load(Ordering::Relaxed);
                self.shared.ai_alerts.store(on, Ordering::Relaxed);
                prefs::set_bool(KEY_AI_ALERTS, on);
            }
            Action::Preset(i) => {
                self.shared.alert_preset.store(i, Ordering::Relaxed);
                prefs::set_int(KEY_ALERT_PRESET, i as i64);
            }
            Action::SysAlerts => {
                let on = !self.shared.sys_alerts.load(Ordering::Relaxed);
                self.shared.sys_alerts.store(on, Ordering::Relaxed);
                prefs::set_bool(KEY_SYS_ALERTS, on);
            }
            Action::ClaudeDesktop => {
                let on = !self.shared.claude_desktop.load(Ordering::Relaxed);
                // 저장을 먼저: AI 스레드는 공유 값이 바뀐 것을 보고 바로 다시 조회하는데,
                // 그때 provider 가 읽는 저장값이 이미 새 값이어야 한다.
                prefs::set_bool(KEY_CLAUDE_DESKTOP, on);
                self.shared.claude_desktop.store(on, Ordering::Relaxed);
                // AI 조회 스레드가 Desktop 슬롯을 바로 다시 조회하도록 깨운다.
                self.shared.ai.wake();
            }
            Action::UpdateCheck => {
                let on = !self.shared.update_check.load(Ordering::Relaxed);
                prefs::set_bool(KEY_UPDATE_CHECK, on);
                self.shared.update_check.store(on, Ordering::Relaxed);
                self.shared.ai.wake();
            }
            Action::Update => {
                let version = self.shared.lock().update.clone();
                if let Some(v) = version {
                    sys::open(&ai::update::release_url(&v));
                }
            }
            Action::Sleep(i) => self.set_sleep(i),
            Action::Autostart => {
                if !sys::set_autostart(!sys::autostart_enabled()) {
                    sys::message_box(
                        t("자동 실행 설정을 바꾸지 못했습니다.", "Could not change the startup setting."),
                        "TrayPaws",
                    );
                }
            }
            Action::Hotkey => {
                let on = !prefs::get_bool(KEY_HOTKEY, false);
                prefs::set_bool(KEY_HOTKEY, on);
                if on {
                    self.hotkey = sys::register_hotkey();
                    if !self.hotkey {
                        prefs::set_bool(KEY_HOTKEY, false);
                        sys::message_box(
                            &crate::tr!(
                                "{} 를 다른 프로그램이 쓰고 있어 등록하지 못했습니다.",
                                "{} is used by another program and could not be registered.",
                                sys::HOTKEY_LABEL
                            ),
                            "TrayPaws",
                        );
                    }
                } else if self.hotkey {
                    sys::unregister_hotkey();
                    self.hotkey = false;
                }
            }
            Action::Language(i) => self.select_language(i),
            Action::Dashboard => self.ui.open(Page::Dashboard, None),
            Action::Settings => self.ui.open(Page::Settings, None),
            Action::CustomFolder => {
                if let Some(dir) = prepare_custom_folder() {
                    sys::open(&dir.display().to_string());
                }
            }
            Action::Copy => {
                let text = summary_text(&self.shared.lock());
                sys::copy_to_clipboard(&text);
            }
            Action::TaskManager => sys::open("taskmgr.exe"),
            Action::OpenUrl(url) => sys::open(url),
            Action::Quit => self.exit = Some(Exit::Quit),
        }
        self.sync_settings();
    }

    fn set_sleep(&mut self, idx: usize) {
        let Some(&(_, _, secs)) = SLEEP_OPTIONS.get(idx) else { return };
        self.sleep_until = match secs {
            0 => None,
            s if s < 0 => Some(None),
            s => Some(Some(Instant::now() + Duration::from_secs(s as u64))),
        };
        sys::prevent_sleep(self.sleep_until.is_some());
        self.sync_settings();
    }

    fn select_language(&mut self, idx: usize) {
        let Some(&(code, _)) = LANGUAGES.get(idx) else { return };
        if prefs::get_string(crate::i18n::KEY_LANGUAGE).as_deref() == code {
            return;
        }
        prefs::set_string(crate::i18n::KEY_LANGUAGE, code);
        if sys::confirm(
            "언어는 다시 시작하면 적용됩니다. 지금 다시 시작할까요?\nThe language applies after a restart. Restart now?",
            "TrayPaws",
        ) {
            self.exit = Some(Exit::Relaunch);
        }
    }

    /// 체크 표시를 현재 설정에 맞춘다. (CheckMenuItem 은 누를 때 스스로 체크가 바뀌므로 항상 다시 맞춘다)
    fn sync_settings(&self) {
        let st = &self.settings;
        let runner = saved_runner();
        for (kind, item) in &st.runner {
            item.set_checked(*kind == runner);
        }
        let speed = speed_source();
        for (i, item) in &st.speed {
            item.set_checked(*i == speed);
        }
        st.status_color.set_checked(prefs::get_bool(KEY_STATUS_COLOR, true));
        let ai_on = self.shared.ai_alerts.load(Ordering::Relaxed);
        st.ai_alerts.set_checked(ai_on);
        let preset = self.shared.alert_preset.load(Ordering::Relaxed);
        for (i, item) in st.presets.iter().enumerate() {
            item.set_checked(i == preset);
            item.set_enabled(ai_on);
        }
        st.sys_alerts.set_checked(self.shared.sys_alerts.load(Ordering::Relaxed));
        st.claude_desktop.set_checked(self.shared.claude_desktop.load(Ordering::Relaxed));
        st.update_check.set_checked(self.shared.update_check.load(Ordering::Relaxed));
        let sleep_idx = match self.sleep_until {
            None => 0,
            Some(None) => SLEEP_OPTIONS.len() - 1,
            // 시간 지정: 고른 항목을 알 수 없으므로 남은 시간으로 가장 가까운 것
            Some(Some(t)) => {
                if t.saturating_duration_since(Instant::now()) > Duration::from_secs(3600) {
                    2
                } else {
                    1
                }
            }
        };
        for (i, item) in st.sleep.iter().enumerate() {
            item.set_checked(i == sleep_idx);
        }
        st.autostart.set_checked(sys::autostart_enabled());
        st.hotkey.set_checked(prefs::get_bool(KEY_HOTKEY, false));
        let saved = prefs::get_string(crate::i18n::KEY_LANGUAGE);
        let lang = LANGUAGES.iter().position(|l| l.0 == saved.as_deref()).unwrap_or(0);
        for (i, item) in st.language.iter().enumerate() {
            item.set_checked(i == lang);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // 다시 시작할 때 새 프로세스가 단축키를 등록할 수 있도록 먼저 놓는다.
        if self.hotkey {
            sys::unregister_hotkey();
        }
    }
}

/// 작업 표시줄 테마에 맞는 아이콘 색
fn base_color(light_taskbar: bool) -> (u8, u8, u8) {
    if light_taskbar {
        (28, 28, 30)
    } else {
        (255, 255, 255)
    }
}

/// 트레이 아이콘에 마우스를 올렸을 때 (Windows 는 128자 제한)
fn tooltip(s: &State) -> String {
    let mut lines = vec![crate::tr!("CPU {:.0}% · 메모리 {:.0}%", "CPU {:.0}% · Memory {:.0}%", s.cpu, s.mem)];
    if let Some(b) = &s.bat {
        lines.push(crate::tr!("배터리 {:.0}%", "Battery {:.0}%", b.pct));
    }
    let ai: Vec<String> = ai::PROVIDERS
        .iter()
        .zip(&s.ai)
        .filter_map(|(name, st)| ai_peak(st).map(|p| format!("{name} {p:.0}%")))
        .collect();
    if !ai.is_empty() {
        lines.push(ai.join(" · "));
    }
    let text = format!("TrayPaws\n{}", lines.join("\n"));
    text.chars().take(127).collect()
}

/// 메뉴 위쪽 지표 줄들. 탭(\t) 뒤는 오른쪽 정렬로 보인다.
fn build_rows(s: &State) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(v) = &s.update {
        rows.push(Row::action(crate::tr!("새 버전 v{v} — 다운로드…", "New version v{v} — Download…"), Action::Update));
        rows.push(Row::sep());
    }
    rows.push(Row::text(format!("CPU   {}\t{:.0}%", bar(s.cpu, BAR_W), s.cpu)));
    rows.push(Row::text(format!("{}   {}\t{:.0}%", t("메모리", "Memory"), bar(s.mem, BAR_W), s.mem)));
    if s.disk.total_gb > 0.0 {
        rows.push(Row::text(format!(
            "{}   {}\t{:.0}% · {:.0} / {:.0} GB",
            t("디스크", "Disk"),
            bar(s.disk.pct, BAR_W),
            s.disk.pct,
            s.disk.used_gb,
            s.disk.total_gb
        )));
    }
    if let Some(b) = &s.bat {
        rows.push(Row::text(format!("{}   {}\t{:.0}% · {}", t("배터리", "Battery"), bar(b.pct, BAR_W), b.pct, esc(&b.remain))));
    }
    let iface = if s.net.iface.is_empty() { String::new() } else { format!(" ({})", esc(&s.net.iface)) };
    rows.push(Row::text(format!(
        "{}{iface}\t↓ {} · ↑ {}",
        t("네트워크", "Network"),
        rate(s.net.down_kb),
        rate(s.net.up_kb)
    )));

    // 상위 프로세스 (누르면 작업 관리자)
    if !s.top.cpu.is_empty() {
        rows.push(Row::sep());
        rows.push(Row::text(t("상위 CPU", "Top CPU").to_string()));
        for (name, pct, _) in &s.top.cpu {
            rows.push(Row::action(format!("    {}\t{pct:.0}%", esc(name)), Action::TaskManager));
        }
        rows.push(Row::text(t("상위 메모리", "Top Memory").to_string()));
        for (name, mb, _) in &s.top.mem {
            let size = if *mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") };
            rows.push(Row::action(format!("    {}\t{size}", esc(name)), Action::TaskManager));
        }
    }

    // AI 사용량 (누르면 서비스 사용량 페이지)
    let mut ai_rows = Vec::new();
    for (name, status) in ai::PROVIDERS.iter().zip(&s.ai) {
        let url = notify::usage_url(name);
        let title = |text: String| match url {
            Some(u) => Row::action(text, Action::OpenUrl(u)),
            None => Row::text(text),
        };
        match status {
            AiStatus::NotConfigured => {}
            AiStatus::Error(msg) => ai_rows.push(title(format!("{name}\t{}", esc(msg)))),
            AiStatus::Ok(u) => {
                let plan = u.plan.as_deref().map(|p| format!(" · {}", esc(p))).unwrap_or_default();
                let when = if u.stale {
                    esc(&u.stale_text(&ago(u.fetched_at)))
                } else {
                    ago(u.fetched_at)
                };
                ai_rows.push(title(format!("{name}{plan}\t{when}")));
                for (i, b) in u.bars.iter().enumerate() {
                    let mut right = format!("{:.0}%", b.pct);
                    if let Some(r) = b.reset_at {
                        right.push_str(&format!(" · {}", time::reset_in(r)));
                    }
                    if let Some(Some(eta)) = u.forecast.get(i) {
                        right.push_str(&crate::tr!(" · {} 소진 예상", " · runs out {}", time::local_clock(*eta)));
                    }
                    ai_rows.push(Row::text(format!("    {:<8} {}\t{right}", esc(&b.label), bar(b.pct, BAR_W))));
                    if let Some(extra) = &b.extra {
                        ai_rows.push(Row::text(format!("        {}", esc(extra))));
                    }
                }
                for note in &u.notes {
                    ai_rows.push(Row::text(format!("    {}", esc(note))));
                }
            }
        }
    }
    if !ai_rows.is_empty() {
        rows.push(Row::sep());
        rows.extend(ai_rows);
    }

    if let Some(api) = &s.ollama_api {
        rows.push(Row::sep());
        let mut text = format!("Ollama · {}\tVRAM {:.1} / {:.1} GB", esc(&api.model), api.vram_gb, api.size_gb);
        if let Some(p) = &s.ollama_proc {
            text.push_str(&format!(" · CPU {:.0}%", p.total_cpu));
        }
        rows.push(Row::text(text));
    }
    rows.push(Row::sep());
    rows
}
