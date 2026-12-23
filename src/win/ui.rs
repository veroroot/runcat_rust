//! 대시보드(트레이 아이콘 근처에 뜨는 작은 창)와 설정 창 — egui (eframe).
//!
//! - 트레이 메시지 루프(메인 스레드)와 별도로, 이 전용 스레드에서 winit 이벤트 루프를 돌린다.
//!   창을 닫으면 eframe 이 돌아오고, 다음 요청 때 같은 이벤트 루프로 다시 연다.
//! - 설정 변경은 직접 하지 않고 `Action` 을 메인 스레드로 보낸다 (트레이 메뉴 체크 · 아이콘 · 단축키를
//!   한 곳에서 처리하도록). 값은 매 프레임 설정 파일 · 공유 상태에서 다시 읽는다.
//! - 한글은 기본 글꼴에 없어 Windows 의 맑은 고딕을 덧붙인다.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Color32, RichText, Sense, Stroke};

use super::app::Action;
use super::{prefs, sys};
use crate::ai::{self, time};
use crate::common::*;
use crate::format::{rate, thousands};
use crate::i18n::t;
use crate::notify;
use crate::state::{AiStatus, Shared, State, TaskStatus};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Dashboard,
    Settings,
}

struct Request {
    page: Page,
    /// 트레이 아이콘을 누른 위치 (물리 픽셀). 없으면 화면 오른쪽 아래.
    anchor: Option<(f64, f64)>,
}

/// 메인 스레드가 창을 여는 데 쓰는 손잡이
pub struct UiHandle {
    tx: Sender<Request>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl UiHandle {
    pub fn start(shared: Arc<Shared>, actions: Sender<Action>, main_thread: u32) -> Self {
        let (tx, rx) = mpsc::channel();
        let ctx = Arc::new(Mutex::new(None));
        let slot = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("traypaws-ui".into())
            .spawn(move || ui_thread(rx, slot, shared, actions, main_thread));
        Self { tx, ctx }
    }

    pub fn open(&self, page: Page, anchor: Option<(f64, f64)>) {
        let _ = self.tx.send(Request { page, anchor });
        // 이미 창이 열려 있으면 깨워서 요청을 처리하게 한다.
        if let Some(ctx) = self.ctx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            ctx.request_repaint();
        }
    }
}

const DASH_W: f32 = 380.0;
const DASH_H: f32 = 600.0;
const SETTINGS_W: f32 = 500.0;
const SETTINGS_H: f32 = 660.0;
/// 지표 이름 칸 폭. 그래프 · 막대는 남은 폭을 모두 쓴다.
const LABEL_W: f32 = 118.0;
const CHART_H: f32 = 22.0;
const NET_HISTORY: usize = 60;

const CPU: Color32 = Color32::from_rgb(59, 153, 252);
const GPU: Color32 = Color32::from_rgb(50, 215, 115);
const MEM: Color32 = Color32::from_rgb(191, 90, 242);
const NET: Color32 = Color32::from_rgb(255, 159, 10);
const DISK: Color32 = Color32::from_rgb(142, 142, 147);
const GOOD: Color32 = Color32::from_rgb(52, 199, 89);
const WARN: Color32 = Color32::from_rgb(255, 159, 10);
const CRIT: Color32 = Color32::from_rgb(255, 69, 58);

fn ui_thread(
    rx: Receiver<Request>,
    slot: Arc<Mutex<Option<egui::Context>>>,
    shared: Arc<Shared>,
    actions: Sender<Action>,
    main_thread: u32,
) {
    // 맑은 고딕(수 MB)은 처음 창을 열 때 읽는다. 대시보드를 쓰지 않으면 메모리에 올리지 않는다.
    let mut fonts: Option<egui::FontDefinitions> = None;
    // 대시보드가 포커스를 잃어 닫힌 시각. 트레이 아이콘을 다시 눌러 닫은 경우 바로 다시 열지 않는다.
    let mut dashboard_closed: Option<Instant> = None;
    while let Ok(mut req) = rx.recv() {
        // 창이 닫혀 있는 동안 쌓인 요청은 마지막 것만 본다.
        while let Ok(r) = rx.try_recv() {
            req = r;
        }
        if req.page == Page::Dashboard
            && req.anchor.is_some()
            && dashboard_closed.is_some_and(|t| t.elapsed() < Duration::from_millis(400))
        {
            continue;
        }
        loop {
            let next: Arc<Mutex<Option<Request>>> = Arc::new(Mutex::new(None));
            let options = native_options(&req);
            let fonts = fonts.get_or_insert_with(load_fonts);
            let (page, fonts, next2, slot2, shared2, actions2) =
                (req.page, fonts.clone(), next.clone(), slot.clone(), shared.clone(), actions.clone());
            let rx_ref = &rx;
            let _ = eframe::run_native(
                "TrayPaws",
                options,
                Box::new(move |cc| {
                    cc.egui_ctx.set_fonts(fonts);
                    *slot2.lock().unwrap_or_else(|e| e.into_inner()) = Some(cc.egui_ctx.clone());
                    Ok(Box::new(UiApp {
                        page,
                        rx: rx_ref,
                        next: next2,
                        shared: shared2,
                        actions: actions2,
                        main_thread,
                        was_focused: false,
                        first_frame: true,
                        net: VecDeque::with_capacity(NET_HISTORY),
                        net_at: None,
                    }))
                }),
            );
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if page == Page::Dashboard {
                dashboard_closed = Some(Instant::now());
            }
            let queued = next.lock().unwrap_or_else(|e| e.into_inner()).take();
            match queued {
                Some(r) => req = r,
                None => break,
            }
        }
    }
}

/// 기본 글꼴 + 맑은 고딕 (한글). 없으면 기본 글꼴만 쓴다.
fn load_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for file in ["malgun.ttf", "malgunsl.ttf"] {
        if let Ok(bytes) = std::fs::read(format!("{windir}\\Fonts\\{file}")) {
            fonts.font_data.insert("malgun".into(), Arc::new(egui::FontData::from_owned(bytes)));
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(family).or_default().push("malgun".into());
            }
            break;
        }
    }
    fonts
}

fn native_options(req: &Request) -> eframe::NativeOptions {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    let viewport = match req.page {
        Page::Dashboard => {
            let (x, y) = dashboard_position(req.anchor);
            egui::ViewportBuilder::default()
                .with_title("TrayPaws")
                .with_inner_size([DASH_W, DASH_H])
                .with_position(pos2(x, y))
                .with_decorations(false)
                .with_resizable(false)
                .with_always_on_top()
                .with_taskbar(false)
        }
        Page::Settings => egui::ViewportBuilder::default()
            .with_title(t("TrayPaws 설정", "TrayPaws Settings"))
            .with_inner_size([SETTINGS_W, SETTINGS_H])
            .with_resizable(false),
    };
    eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        centered: req.page == Page::Settings,
        event_loop_builder: Some(Box::new(|builder: &mut eframe::EventLoopBuilder<eframe::UserEvent>| {
            builder.with_any_thread(true);
        })),
        ..Default::default()
    }
}

/// 대시보드 위치 (논리 좌표): 누른 곳 근처, 작업 표시줄 위(또는 아래)로 화면 안에 들어오게.
fn dashboard_position(anchor: Option<(f64, f64)>) -> (f32, f32) {
    let scale = sys::dpi_scale();
    let (l, tp, r, b) = sys::work_area().unwrap_or((0, 0, (1920.0 * scale) as i32, (1040.0 * scale) as i32));
    let (l, tp, r, b) = (l as f64 / scale, tp as f64 / scale, r as f64 / scale, b as f64 / scale);
    let (w, h) = (DASH_W as f64, DASH_H as f64);
    let margin = 12.0;
    let (ax, ay) = anchor.map_or((r, b), |(x, y)| (x / scale, y / scale));
    let x = (ax - w / 2.0).clamp(l + margin, (r - w - margin).max(l + margin));
    // 작업 표시줄이 위에 있으면 아래로 펼친다.
    let y = if ay < (tp + b) / 2.0 { tp + margin } else { (b - h - margin).max(tp + margin) };
    (x as f32, y as f32)
}

struct UiApp<'a> {
    page: Page,
    rx: &'a Receiver<Request>,
    next: Arc<Mutex<Option<Request>>>,
    shared: Arc<Shared>,
    actions: Sender<Action>,
    main_thread: u32,
    was_focused: bool,
    first_frame: bool,
    net: VecDeque<f64>,
    net_at: Option<Instant>,
}

impl UiApp<'_> {
    fn send(&self, ctx: &egui::Context, action: Action) {
        let _ = self.actions.send(action);
        sys::wake_thread(self.main_thread);
        // 메인 스레드가 반영한 값을 곧 다시 읽는다.
        ctx.request_repaint_after(Duration::from_millis(150));
    }

    /// 다른 창으로 바꿔 연다 (대시보드 ↔ 설정은 창 모양이 달라 새로 만든다).
    fn switch(&self, ctx: &egui::Context, page: Page) {
        *self.next.lock().unwrap_or_else(|e| e.into_inner()) = Some(Request { page, anchor: None });
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for UiApp<'_> {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 메인 스레드에서 온 새 요청
        while let Ok(req) = self.rx.try_recv() {
            if req.page == self.page {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else {
                *self.next.lock().unwrap_or_else(|e| e.into_inner()) = Some(req);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if self.first_frame {
            self.first_frame = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.page == Page::Dashboard {
            // 한 번 포커스를 받은 뒤 다른 곳을 누르거나 Esc 를 누르면 닫는다 (Windows 플라이아웃처럼).
            let focused = ctx.input(|i| i.viewport().focused);
            if focused == Some(true) {
                self.was_focused = true;
            } else if focused == Some(false) && self.was_focused {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let s: State = self.shared.lock().clone();
        if self.net_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.net_at = Some(Instant::now());
            if self.net.len() == NET_HISTORY {
                self.net.pop_front();
            }
            self.net.push_back(s.net.down_kb + s.net.up_kb);
        }
        egui::Frame::central_panel(ui.style()).show(ui, |ui| match self.page {
            Page::Dashboard => self.dashboard(ui, &s),
            Page::Settings => self.settings(ui),
        });
    }
}

// ── 대시보드 ────────────────────────────────────────────────────────────

/// 설정 창 버튼 아래의 결과 문구. 실패는 주황으로 보여 준다.
fn task_status(ui: &mut egui::Ui, status: &TaskStatus) {
    let (text, failed) = status.text();
    if !text.is_empty() {
        let text = RichText::new(text).small();
        ui.label(if failed { text.color(WARN) } else { text.weak() });
    }
}

fn load_color(pct: f64, normal: Color32) -> Color32 {
    if pct >= 85.0 {
        CRIT
    } else if pct >= 70.0 {
        WARN
    } else {
        normal
    }
}

fn sparkline(ui: &mut egui::Ui, values: &[f64], max: f64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), CHART_H), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, ui.visuals().faint_bg_color);
    if values.len() < 2 || max <= 0.0 {
        return;
    }
    let n = values.len() as f32 - 1.0;
    let points: Vec<egui::Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let y = (v / max).clamp(0.0, 1.0) as f32;
            pos2(rect.left() + rect.width() * i as f32 / n, rect.bottom() - 2.0 - (rect.height() - 4.0) * y)
        })
        .collect();
    painter.line(points, Stroke::new(1.5, color));
}

fn bar(ui: &mut egui::Ui, pct: f64, color: Color32, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 8.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
    let mut fill = rect;
    fill.set_width(rect.width() * (pct / 100.0).clamp(0.0, 1.0) as f32);
    if fill.width() > 0.5 {
        painter.rect_filled(fill, 4.0, color);
    }
}

enum Chart<'a> {
    Spark(&'a [f64], f64, Color32),
    Bar(f64, Color32),
}

/// [이름 / 세부]  ...  [값 / 그래프]
fn metric_row(ui: &mut egui::Ui, title: &str, detail: &str, value: &str, value_color: Color32, chart: Chart) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(LABEL_W);
            ui.label(RichText::new(title).strong());
            ui.add(egui::Label::new(RichText::new(detail).small().weak()).truncate());
        });
        // 남은 폭 전체: 값은 오른쪽 정렬, 그래프 · 막대는 왼쪽 끝부터 오른쪽 끝까지
        ui.vertical(|ui| {
            let width = ui.available_width();
            ui.set_width(width);
            ui.with_layout(egui::Layout::top_down(egui::Align::Max), |ui| {
                ui.label(RichText::new(value).strong().monospace().color(value_color));
            });
            match chart {
                Chart::Spark(v, max, c) => sparkline(ui, v, max, c),
                Chart::Bar(p, c) => {
                    ui.add_space(6.0);
                    bar(ui, p, c, width);
                }
            }
        });
    });
    ui.separator();
}

impl UiApp<'_> {
    fn dashboard(&mut self, ui: &mut egui::Ui, s: &State) {
        let text = ui.visuals().text_color();
        ui.horizontal(|ui| {
            ui.heading("TrayPaws");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(t("설정", "Settings")).clicked() {
                    self.switch(ui.ctx(), Page::Settings);
                }
                if ui.button(t("작업 관리자", "Task Manager")).clicked() {
                    sys::open("taskmgr.exe");
                }
            });
        });
        if let Some(v) = &s.update {
            let text = crate::tr!("새 버전 v{v} — 다운로드 페이지 열기", "New version v{v} — open the download page");
            if ui.link(text).clicked() {
                sys::open(&crate::ai::update::release_url(v));
            }
        }
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let hist = |q: &VecDeque<f64>| q.iter().copied().collect::<Vec<f64>>();
            metric_row(
                ui,
                "CPU",
                &crate::tr!("코어 {}개", "{} cores", std::thread::available_parallelism().map_or(0, |n| n.get())),
                &format!("{:.0}%", s.cpu),
                load_color(s.cpu, text),
                Chart::Spark(&hist(&s.history.cpu), 100.0, CPU),
            );
            let gpu = s.gpu.device as f64;
            metric_row(
                ui,
                "GPU",
                t("가장 바쁜 엔진 기준", "Busiest engine"),
                &format!("{gpu:.0}%"),
                load_color(gpu, text),
                Chart::Spark(&hist(&s.history.gpu), 100.0, GPU),
            );
            metric_row(
                ui,
                t("메모리", "Memory"),
                t("최근 1분", "Last minute"),
                &format!("{:.0}%", s.mem),
                load_color(s.mem, text),
                Chart::Spark(&hist(&s.history.mem), 100.0, MEM),
            );
            if s.disk.total_gb > 0.0 {
                metric_row(
                    ui,
                    t("디스크", "Disk"),
                    &format!("{:.0} / {:.0} GB", s.disk.used_gb, s.disk.total_gb),
                    &format!("{:.0}%", s.disk.pct),
                    load_color(s.disk.pct, text),
                    Chart::Bar(s.disk.pct, DISK),
                );
            }
            if let Some(b) = &s.bat {
                let color = if !b.plugged && b.pct <= 10.0 {
                    CRIT
                } else if !b.plugged && b.pct <= 20.0 {
                    WARN
                } else if b.plugged && b.pct >= 80.0 {
                    GOOD
                } else {
                    text
                };
                let value = if b.plugged { format!("⚡ {:.0}%", b.pct) } else { format!("{:.0}%", b.pct) };
                let bar_color = if !b.plugged && b.pct <= 20.0 { CRIT } else { GOOD };
                metric_row(ui, t("배터리", "Battery"), &b.remain, &value, color, Chart::Bar(b.pct, bar_color));
            }
            let net = hist(&self.net);
            let max = net.iter().copied().fold(50.0, f64::max);
            let iface = if s.net.iface.is_empty() { "-".to_string() } else { s.net.iface.clone() };
            metric_row(
                ui,
                t("네트워크", "Network"),
                &format!("{iface} · ↑ {}", rate(s.net.up_kb)),
                &format!("↓ {}", rate(s.net.down_kb)),
                text,
                Chart::Spark(&net, max, NET),
            );

            self.ai_section(ui, s);
            self.top_section(ui, s);

            if let Some(api) = &s.ollama_api {
                ui.add_space(4.0);
                ui.label(RichText::new("Ollama").strong());
                let mut line = format!("{} · VRAM {:.1} / {:.1} GB", api.model, api.vram_gb, api.size_gb);
                if api.context > 0 {
                    line.push_str(&format!(" · ctx {}", thousands(api.context)));
                }
                ui.label(RichText::new(line).small());
                if let Some(p) = &s.ollama_proc {
                    ui.label(RichText::new(format!("CPU {:.0}% · RAM {:.1} GB", p.total_cpu, p.mem_mb / 1024.0)).small().weak());
                }
            }
        });
    }

    fn ai_section(&self, ui: &mut egui::Ui, s: &State) {
        let any = s.ai.iter().any(|st| !matches!(st, AiStatus::NotConfigured));
        if !any {
            return;
        }
        ui.add_space(4.0);
        ui.label(RichText::new(t("AI 사용량", "AI Usage")).strong());
        for (name, status) in ai::PROVIDERS.iter().zip(&s.ai) {
            match status {
                AiStatus::NotConfigured => {}
                AiStatus::Error(msg) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(*name).strong());
                        ui.label(RichText::new(msg).small().color(WARN));
                    });
                }
                AiStatus::Ok(u) => {
                    ui.horizontal(|ui| {
                        let title = ui.add(egui::Label::new(RichText::new(*name).strong().underline()).sense(Sense::click()));
                        if title.clicked() {
                            if let Some(url) = notify::usage_url(name) {
                                sys::open(url);
                            }
                        }
                        if let Some(plan) = &u.plan {
                            ui.label(RichText::new(plan).small().weak());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let when = if u.stale {
                                u.stale_text(&ago(u.fetched_at))
                            } else {
                                ago(u.fetched_at)
                            };
                            ui.label(RichText::new(when).small().weak());
                        });
                    });
                    for (i, b) in u.bars.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_sized([70.0, 16.0], egui::Label::new(RichText::new(&b.label).monospace().small()));
                            let mut right = format!("{:.0}%", b.pct);
                            if let Some(r) = b.reset_at {
                                right.push_str(&format!(" · {}", time::reset_in(r)));
                            }
                            // 오른쪽 끝에 값, 그 사이 남은 폭은 막대로 채운다.
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(right).small());
                                let width = (ui.available_width() - 6.0).max(40.0);
                                bar(ui, b.pct, load_color(b.pct, CPU), width);
                            });
                        });
                        if let Some(Some(eta)) = u.forecast.get(i) {
                            ui.label(
                                RichText::new(crate::tr!(
                                    "    이 속도면 {} 소진",
                                    "    runs out at {} at this pace",
                                    time::local_clock(*eta)
                                ))
                                .small()
                                .color(CRIT),
                            );
                        }
                        if let Some(extra) = &b.extra {
                            ui.label(RichText::new(format!("    {extra}")).small().weak());
                        }
                    }
                    for note in &u.notes {
                        ui.label(RichText::new(format!("  {note}")).small().weak());
                    }
                }
            }
        }
        ui.separator();
    }

    fn top_section(&self, ui: &mut egui::Ui, s: &State) {
        if s.top.cpu.is_empty() {
            return;
        }
        ui.add_space(4.0);
        let rows: [(&str, Vec<(String, String, u32)>); 2] = [
            (
                t("상위 CPU", "Top CPU"),
                s.top.cpu.iter().map(|(n, p, pid)| (n.clone(), format!("{p:.0}%"), *pid)).collect(),
            ),
            (
                t("상위 메모리", "Top Memory"),
                s.top
                    .mem
                    .iter()
                    .map(|(n, mb, pid)| {
                        let v = if *mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") };
                        (n.clone(), v, *pid)
                    })
                    .collect(),
            ),
        ];
        for (title, list) in rows {
            ui.label(RichText::new(title).strong());
            for (name, value, pid) in list {
                ui.horizontal(|ui| {
                    let short: String = if name.chars().count() > 34 {
                        name.chars().take(33).chain(['…']).collect()
                    } else {
                        name.clone()
                    };
                    ui.label(RichText::new(short).small()).on_hover_text(format!("{name} (PID {pid})"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(t("종료", "Quit")).clicked() {
                            terminate(&name, pid);
                        }
                        ui.label(RichText::new(value).small().monospace());
                    });
                });
            }
        }
        ui.separator();
    }

    // ── 설정 ──────────────────────────────────────────────────────────

    fn settings(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.heading(t("일반", "General"));
            let mut autostart = sys::autostart_enabled();
            if ui.checkbox(&mut autostart, t("Windows 시작 시 자동 실행", "Launch at Windows startup")).changed() {
                self.send(&ctx, Action::Autostart);
            }
            let mut hotkey = prefs::get_bool(KEY_HOTKEY, false);
            let label = crate::tr!("단축키 {} 로 대시보드 열기", "Open the dashboard with {}", sys::HOTKEY_LABEL);
            if ui.checkbox(&mut hotkey, label).changed() {
                self.send(&ctx, Action::Hotkey);
            }
            let mut update_check = self.shared.update_check.load(Ordering::Relaxed);
            if ui.checkbox(&mut update_check, t("새 버전 확인 (하루 1번, GitHub 릴리스)", "Check for updates (daily, GitHub releases)")).changed() {
                self.send(&ctx, Action::UpdateCheck);
            }
            let (update_status, notify_status) = {
                let s = self.shared.lock();
                (s.update_status.clone(), s.notify_status.clone())
            };
            if ui.button(t("지금 확인", "Check now")).clicked() {
                ai::update::check_now(&self.shared);
                ctx.request_repaint_after(Duration::from_millis(150));
            }
            task_status(ui, &update_status);
            let saved = prefs::get_string(crate::i18n::KEY_LANGUAGE);
            let current = LANGUAGES.iter().position(|l| l.0 == saved.as_deref()).unwrap_or(0);
            let mut lang = current;
            ui.horizontal(|ui| {
                ui.label("언어 / Language");
                egui::ComboBox::from_id_salt("language").selected_text(LANGUAGES[current].1).show_ui(ui, |ui| {
                    for (i, l) in LANGUAGES.iter().enumerate() {
                        ui.selectable_value(&mut lang, i, l.1);
                    }
                });
            });
            if lang != current {
                self.send(&ctx, Action::Language(lang));
            }

            ui.add_space(12.0);
            ui.heading(t("러너", "Runner"));
            let runner = saved_runner();
            let mut kind = runner;
            ui.horizontal(|ui| {
                ui.label(t("모양", "Shape"));
                let current = RUNNER_MENU.iter().find(|r| r.0 == runner).map_or("", |r| pick(r.1, r.2));
                egui::ComboBox::from_id_salt("runner").selected_text(current).show_ui(ui, |ui| {
                    for &(k, ko, en) in &RUNNER_MENU {
                        ui.selectable_value(&mut kind, k, pick(ko, en));
                    }
                });
                if ui.button(t("사용자 이미지 폴더 열기…", "Open Custom Images Folder…")).clicked() {
                    if let Some(dir) = prepare_custom_folder() {
                        sys::open(&dir.display().to_string());
                    }
                }
            });
            if kind != runner {
                self.send(&ctx, Action::Runner(kind));
            }
            let speed = speed_source();
            let mut sp = speed;
            ui.horizontal(|ui| {
                ui.label(t("달리는 속도 기준", "Speed follows"));
                egui::ComboBox::from_id_salt("speed").selected_text(pick(SPEED_SOURCES[speed].0, SPEED_SOURCES[speed].1)).show_ui(
                    ui,
                    |ui| {
                        for (i, (ko, en)) in SPEED_SOURCES.iter().enumerate() {
                            ui.selectable_value(&mut sp, i, pick(ko, en));
                        }
                    },
                );
            });
            if sp != speed {
                self.send(&ctx, Action::Speed(sp));
            }
            let mut color = prefs::get_bool(KEY_STATUS_COLOR, true);
            if ui.checkbox(&mut color, t("상태 색 표시 (경고 시 주황 · 빨강)", "Status color (orange / red on warnings)")).changed() {
                self.send(&ctx, Action::StatusColor);
            }
            ui.label(
                RichText::new(t(
                    "빨강: AI 한도 95% 이상 · 배터리 10% 이하 / 주황: AI 한도 80% 이상 · 배터리 20% 이하",
                    "Red: AI limit 95%+ · battery 10% or less / Orange: AI limit 80%+ · battery 20% or less",
                ))
                .small()
                .weak(),
            );

            ui.add_space(12.0);
            ui.heading(t("알림", "Notifications"));
            let ai_on = self.shared.ai_alerts.load(Ordering::Relaxed);
            let mut ai_alerts = ai_on;
            if ui
                .checkbox(
                    &mut ai_alerts,
                    t("AI 사용량 경고 (한도 사용률이 기준 이상일 때)", "AI usage alerts (when a limit reaches the threshold)"),
                )
                .changed()
            {
                self.send(&ctx, Action::AiAlerts);
            }
            let preset = self.shared.alert_preset.load(Ordering::Relaxed);
            let mut pr = preset;
            ui.add_enabled_ui(ai_on, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t("기준", "Threshold"));
                    egui::ComboBox::from_id_salt("preset").selected_text(notify::preset_label(preset)).show_ui(ui, |ui| {
                        for i in 0..notify::ALERT_PRESETS.len() {
                            ui.selectable_value(&mut pr, i, notify::preset_label(i));
                        }
                    });
                });
            });
            if pr != preset {
                self.send(&ctx, Action::Preset(pr));
            }
            ui.label(RichText::new(pick(AI_ALERT_HELP_KO, AI_ALERT_HELP_EN)).small().weak());
            let mut sys_alerts = self.shared.sys_alerts.load(Ordering::Relaxed);
            if ui.checkbox(&mut sys_alerts, t("배터리 부족 알림 (20% · 10%)", "Low battery alerts (20% · 10%)")).changed() {
                self.send(&ctx, Action::SysAlerts);
            }
            if ui.button(t("테스트 알림 보내기", "Send test notification")).clicked() {
                notify::send_test(&self.shared);
                ctx.request_repaint_after(Duration::from_millis(150));
            }
            task_status(ui, &notify_status);

            ui.add_space(12.0);
            ui.heading(t("Claude Desktop", "Claude Desktop"));
            let mut cd = self.shared.claude_desktop.load(Ordering::Relaxed);
            if ui
                .checkbox(
                    &mut cd,
                    t("Claude Desktop 사용량도 표시", "Also show Claude Desktop usage"),
                )
                .changed()
            {
                self.send(&ctx, Action::ClaudeDesktop);
            }
            ui.label(
                RichText::new(t(
                    "Claude Code 와 다른 계정을 Desktop 에서 쓸 때, Desktop 의 로그인 정보를 읽어 사용량을 따로 보여 줍니다. 읽기만 하며 갱신하지 않습니다. Claude Code 와 같은 계정이면 Claude 줄만 보입니다.",
                    "Reads the Claude Desktop login to show its usage separately, for when Desktop uses a different account than Claude Code. Read-only; never refreshed. If it is the same account as Claude Code, only the Claude row is shown.",
                ))
                .small()
                .weak(),
            );

            ui.add_space(16.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("TrayPaws {}", env!("CARGO_PKG_VERSION"))).small().weak());
                if ui.link(RichText::new("GitHub").small()).clicked() {
                    sys::open(APP_REPO_URL);
                }
                ui.label(RichText::new("·").small().weak());
                if ui.link(RichText::new(pick(ORIGINAL_CREDIT_KO, ORIGINAL_CREDIT_EN)).small()).clicked() {
                    sys::open(ORIGINAL_REPO_URL);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t("대시보드", "Dashboard")).clicked() {
                        self.switch(ui.ctx(), Page::Dashboard);
                    }
                });
            });
        });
    }
}

/// 확인을 받고 프로세스를 끝낸다.
fn terminate(name: &str, pid: u32) {
    let question = crate::tr!(
        "{name} (PID {pid}) 을(를) 종료할까요?\n저장하지 않은 작업은 사라질 수 있습니다.",
        "Quit {name} (PID {pid})?\nUnsaved work may be lost."
    );
    if sys::confirm(&question, "TrayPaws") {
        if let Err(msg) = sys::terminate_process(pid, name) {
            sys::message_box(&msg, "TrayPaws");
        }
    }
}

/// 언어 선택지: (저장값, 표시 이름). None = 시스템 설정 따름
pub const LANGUAGES: [(Option<&str>, &str); 3] = [(None, "자동 / Auto"), (Some("ko"), "한국어"), (Some("en"), "English")];

pub fn saved_runner() -> usize {
    let kind = prefs::get_int(KEY_RUNNER).and_then(|k| usize::try_from(k).ok()).unwrap_or(RUNNER_DEFAULT);
    if RUNNER_MENU.iter().any(|r| r.0 == kind) {
        kind
    } else {
        RUNNER_DEFAULT
    }
}

pub fn speed_source() -> usize {
    prefs::get_int(KEY_SPEED_SOURCE)
        .and_then(|i| usize::try_from(i).ok())
        .filter(|i| *i < SPEED_SOURCES.len())
        .unwrap_or(0)
}
