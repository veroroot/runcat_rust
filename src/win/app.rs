//! 트레이 아이콘 · 메뉴 · 애니메이션 (메인 스레드).
//!
//! - 아이콘: 부하에 따라 빨리 달리는 러너. 작업 표시줄 테마(밝음/어두움)와 상태 색을 따른다.
//! - 메뉴(왼쪽 · 오른쪽 클릭): 시스템 지표, 상위 프로세스, AI 사용량, Ollama, 빠른 설정.
//! - 메뉴는 열려 있는 동안 Windows 가 그리므로 내용은 닫혀 있을 때 1초마다 갱신해 둔다.
//!   메뉴 줄 구성이 바뀔 때(AI 서비스 로그인 등)만 지표 부분을 다시 끼워 넣는다.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tiny_skia::Pixmap;
use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT, WM_QUIT,
};

use super::{icons, prefs, sys};
use crate::ai::{self, time};
use crate::common::*;
use crate::format::{animation_interval, bar, rate};
use crate::i18n::t;
use crate::notify;
use crate::state::{AiStatus, Shared, State};

/// 언어 선택지: (저장값, 표시 이름). None = 시스템 설정 따름
const LANGUAGES: [(Option<&str>, &str); 3] = [(None, "자동 / Auto"), (Some("ko"), "한국어"), (Some("en"), "English")];
/// Windows 에서 고를 수 있는 속도 기준 (GPU 는 아직 측정하지 않는다)
const WIN_SPEED_SOURCES: [usize; 3] = [0, 1, 3];
/// 메뉴 · 툴팁 갱신 주기
const REFRESH: Duration = Duration::from_secs(1);
/// 작업 표시줄 테마 확인 주기
const THEME_CHECK: Duration = Duration::from_secs(10);
const BAR_W: usize = 10;

#[derive(Clone, PartialEq)]
enum Action {
    Runner(usize),
    Speed(usize),
    StatusColor,
    AiAlerts,
    Preset(usize),
    SysAlerts,
    Sleep(usize),
    Autostart,
    Language(usize),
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
    sleep: Vec<CheckMenuItem>,
    autostart: CheckMenuItem,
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
    icons: Vec<icons::IconImage>,
    icon_key: Option<(u32, (u8, u8, u8))>,
    frame: usize,
    light_taskbar: bool,
    theme_checked: Instant,

    /// 잠자기 방지: None = 끔, Some(None) = 계속, Some(Some(t)) = t 까지
    sleep_until: Option<Option<Instant>>,
    exit: Option<Exit>,
}

/// 저장된 알림 설정을 공유 상태에 반영한다. 백그라운드 스레드가 첫 결과를 내기 전에 호출.
pub fn load_alert_settings(shared: &Shared) {
    shared.ai_alerts.store(prefs::get_bool(KEY_AI_ALERTS, true), Ordering::Relaxed);
    let preset = usize::try_from(prefs::get_int(KEY_ALERT_PRESET).unwrap_or(0)).unwrap_or(0);
    shared.alert_preset.store(preset.min(notify::ALERT_PRESETS.len() - 1), Ordering::Relaxed);
    shared.sys_alerts.store(prefs::get_bool(KEY_SYS_ALERTS, true), Ordering::Relaxed);
}

/// 메뉴 글자에서 '&' 는 밑줄(단축 글자) 표시이므로 그대로 보이게 바꾼다.
fn esc(s: &str) -> String {
    s.replace('&', "&&")
}

fn saved_runner() -> usize {
    let kind = prefs::get_int(KEY_RUNNER).and_then(|k| usize::try_from(k).ok()).unwrap_or(RUNNER_CAT);
    match kind {
        RUNNER_DOG | RUNNER_RABBIT | RUNNER_TURTLE => kind,
        _ => RUNNER_CAT,
    }
}

fn runner_pngs(kind: usize) -> &'static [&'static [u8]] {
    match kind {
        RUNNER_DOG => &DOG_PNGS,
        RUNNER_RABBIT => &RABBIT_PNGS,
        RUNNER_TURTLE => &TURTLE_PNGS,
        _ => &CAT_PNGS,
    }
}

fn speed_source() -> usize {
    prefs::get_int(KEY_SPEED_SOURCE)
        .and_then(|i| usize::try_from(i).ok())
        .filter(|i| WIN_SPEED_SOURCES.contains(i))
        .unwrap_or(0)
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
            .filter(|r| r.0 != RUNNER_CUSTOM)
            .map(|&(kind, ko, en)| (kind, check(&mut actions, pick(ko, en), Action::Runner(kind))))
            .collect();
        let speed: Vec<(usize, CheckMenuItem)> = WIN_SPEED_SOURCES
            .iter()
            .map(|&i| {
                let (ko, en) = SPEED_SOURCES[i];
                let (ko, en) = if i == 0 { ("CPU (기본)", "CPU (default)") } else { (ko, en) };
                (i, check(&mut actions, pick(ko, en), Action::Speed(i)))
            })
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
        let sleep: Vec<CheckMenuItem> = SLEEP_OPTIONS
            .iter()
            .enumerate()
            .map(|(i, &(ko, en, _))| check(&mut actions, pick(ko, en), Action::Sleep(i)))
            .collect();
        let autostart = check(&mut actions, t("Windows 시작 시 자동 실행", "Launch at Windows startup"), Action::Autostart);
        let language: Vec<CheckMenuItem> =
            LANGUAGES.iter().enumerate().map(|(i, l)| check(&mut actions, l.1, Action::Language(i))).collect();

        let runner_menu = Submenu::new(t("러너 모양", "Runner"), true);
        for (_, item) in &runner {
            runner_menu.append(item).map_err(err)?;
        }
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
                &PredefinedMenuItem::separator(),
                &autostart,
                &language_menu,
            ])
            .map_err(err)?;

        let copy = plain(&mut actions, t("상태 요약 복사", "Copy Status Summary"), Action::Copy);
        let taskmgr = plain(&mut actions, t("작업 관리자 열기", "Open Task Manager"), Action::TaskManager);
        let quit = plain(&mut actions, t("RunCat 종료", "Quit RunCat"), Action::Quit);
        menu.append_items(&[
            &sleep_menu,
            &settings_menu,
            &PredefinedMenuItem::separator(),
            &copy,
            &taskmgr,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(err)?;

        let frames = icons::decode(runner_pngs(saved_runner()));
        let size = sys::tray_icon_px();
        let light = sys::taskbar_is_light();
        let first = frames
            .first()
            .and_then(|f| icons::render(f, size, base_color(light)))
            .ok_or("runner image")?;
        let icon = Icon::from_rgba(first.rgba, size, size).map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip("RunCat")
            .with_icon(icon)
            .build()
            .map_err(|e| e.to_string())?;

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
                sleep,
                autostart,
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
        };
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
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Ok(event) = MenuEvent::receiver().try_recv() {
                if let Some(action) = self.actions.get(&event.id).cloned() {
                    self.handle(action);
                }
            }
            // 트레이 클릭 이벤트는 쓰지 않지만 쌓이지 않게 비운다.
            while TrayIconEvent::receiver().try_recv().is_ok() {}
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
            let load = match speed_source() {
                3 => ai_peak_all(&s).unwrap_or(0.0),
                _ => s.cpu,
            };
            let tint = if prefs::get_bool(KEY_STATUS_COLOR, true) { status_tint(&s) } else { None };
            (load, s.bat.as_ref().map_or(true, |b| b.plugged), tint)
        };
        let color = tint.map_or(base_color(self.light_taskbar), |(r, g, b)| {
            ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
        });
        let size = sys::tray_icon_px();
        if self.icon_key != Some((size, color)) {
            self.icons = self.frames.iter().filter_map(|f| icons::render(f, size, color)).collect();
            self.icon_key = Some((size, color));
        }
        if !self.icons.is_empty() {
            self.frame = (self.frame + 1) % self.icons.len();
            let img = &self.icons[self.frame];
            if let Ok(icon) = Icon::from_rgba(img.rgba.clone(), img.size, img.size) {
                let _ = self.tray.set_icon(Some(icon));
            }
        }
        // 배터리 사용 중 + 저부하면 1.5배 느리게
        animation_interval(load) * if !plugged && load < 20.0 { 1.5 } else { 1.0 }
    }

    fn set_runner(&mut self, kind: usize) {
        self.frames = icons::decode(runner_pngs(kind));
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
            Action::Runner(kind) => {
                prefs::set_int(KEY_RUNNER, kind as i64);
                self.set_runner(kind);
            }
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
            Action::Sleep(i) => self.set_sleep(i),
            Action::Autostart => {
                if !sys::set_autostart(!sys::autostart_enabled()) {
                    sys::message_box(
                        t("자동 실행 설정을 바꾸지 못했습니다.", "Could not change the startup setting."),
                        "RunCat",
                    );
                }
            }
            Action::Language(i) => self.select_language(i),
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
            "RunCat",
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
        let saved = prefs::get_string(crate::i18n::KEY_LANGUAGE);
        let lang = LANGUAGES.iter().position(|l| l.0 == saved.as_deref()).unwrap_or(0);
        for (i, item) in st.language.iter().enumerate() {
            item.set_checked(i == lang);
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
    let text = format!("RunCat\n{}", lines.join("\n"));
    text.chars().take(127).collect()
}

/// 메뉴 위쪽 지표 줄들. 탭(\t) 뒤는 오른쪽 정렬로 보인다.
fn build_rows(s: &State) -> Vec<Row> {
    let mut rows = Vec::new();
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
                    crate::tr!("갱신 실패 · {} 값", "update failed · from {}", ago(u.fetched_at))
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
