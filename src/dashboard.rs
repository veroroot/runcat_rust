//! 메뉴 맨 위에 넣는 시스템 대시보드 카드 (메뉴 항목의 view).
//!
//! 둥근 카드 안에 CPU · GPU · 메모리 · 디스크 · 배터리 · 네트워크 행을 두고,
//! 각 행은 [아이콘] [이름 / 세부 정보] [값 / 미니 그래프 또는 막대] 로 구성한다.
//! 메뉴 폭은 가장 긴 항목(AI 사용량 줄 등)에 맞춰지므로, 카드는 메뉴 폭을 따라 늘어나게 한다:
//! 카드 · 구분선 · 세부 정보는 폭이 늘어나고, 값 · 그래프는 오른쪽 끝에 붙어 있다.
//! 레이아웃 아이디어는 RunCatNeo 대시보드를 참고했고, 코드는 AppKit 기본 뷰로 새로 만들었다.

use std::cell::RefCell;
use std::collections::VecDeque;

use crate::appkit::{self, top_rect, Id, OwnedCGColor, Size};
use crate::format::{rate, thousands};
use crate::graph;
use crate::state::State;

pub const WIDTH: f64 = 330.0;
const MARGIN: f64 = 8.0;
const CARD_PAD: f64 = 4.0;
const ROW_H: f64 = 44.0;
const ROWS: usize = 6;
pub const HEIGHT: f64 = MARGIN * 2.0 + CARD_PAD * 2.0 + ROW_H * ROWS as f64;

/// 네트워크 미니 그래프용 기록 길이 (초)
const NET_HISTORY: usize = 60;

const NET_COLOR: (u8, u8, u8) = (255, 159, 10);
const DISK_COLOR: (u8, u8, u8) = (142, 142, 147);
const BAT_COLOR: (u8, u8, u8) = (52, 199, 89);
const BAT_LOW_COLOR: (u8, u8, u8) = (255, 69, 58);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Cpu,
    Gpu,
    Mem,
    Disk,
    Battery,
    Net,
}

const KINDS: [Kind; ROWS] = [Kind::Cpu, Kind::Gpu, Kind::Mem, Kind::Disk, Kind::Battery, Kind::Net];

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Cpu => "CPU",
            Kind::Gpu => "GPU",
            Kind::Mem => crate::i18n::t("메모리", "Memory"),
            Kind::Disk => crate::i18n::t("디스크", "Disk"),
            Kind::Battery => crate::i18n::t("배터리", "Battery"),
            Kind::Net => crate::i18n::t("네트워크", "Network"),
        }
    }

    fn symbols(self) -> &'static [&'static str] {
        match self {
            Kind::Cpu => &["cpu"],
            Kind::Gpu => &["square.stack.3d.up"],
            Kind::Mem => &["memorychip"],
            Kind::Disk => &["internaldrive"],
            Kind::Battery => &["battery.75", "bolt"],
            Kind::Net => &["network"],
        }
    }
}

struct Row {
    kind: Kind,
    value: Id,
    detail: Id,
    chart: Id,
}

struct Colors {
    normal: Id,
    secondary: Id,
    warn: Id,
    crit: Id,
    good: Id,
}

pub struct Dashboard {
    pub view: Id,
    rows: Vec<Row>,
    colors: Colors,
    net_history: RefCell<VecDeque<f64>>,
}

fn png_image(png: Option<Vec<u8>>, w: f64, h: f64) -> Option<Id> {
    appkit::image_from_png(&png?, Some(Size { width: w, height: h }), None, false)
}

impl Dashboard {
    pub fn new() -> Self {
        let view = appkit::new_view(top_rect(HEIGHT, 0.0, 0.0, WIDTH, HEIGHT));
        let card_h = HEIGHT - MARGIN * 2.0;
        let card = appkit::new_view(top_rect(HEIGHT, MARGIN, MARGIN, WIDTH - MARGIN * 2.0, card_h));
        appkit::set_view_background(&card, &OwnedCGColor::srgb(0.5, 0.5, 0.5, 0.12), 10.0);
        appkit::set_autoresizing(&view, appkit::RESIZE_WIDTH);
        appkit::set_autoresizing(&card, appkit::RESIZE_WIDTH);
        appkit::add_subview(&view, &card);

        let colors = Colors {
            normal: appkit::label_color(),
            secondary: appkit::secondary_label_color(),
            warn: appkit::system_orange(),
            crit: appkit::system_red(),
            good: appkit::system_green(),
        };
        let title_font = appkit::system_font(12.5, true);
        let value_font = appkit::monospaced_digit_font(12.5, true);
        let detail_font = appkit::monospaced_digit_font(10.5, false);

        let cw = WIDTH - MARGIN * 2.0;
        let chart_x = cw - 12.0 - graph::SPARK_W;
        let mut rows = Vec::with_capacity(ROWS);
        for (i, kind) in KINDS.iter().enumerate() {
            let top = CARD_PAD + i as f64 * ROW_H;
            // 행 사이 구분선
            if i > 0 {
                let line = appkit::new_view(top_rect(card_h, 40.0, top, cw - 52.0, 1.0));
                appkit::set_view_background(&line, &OwnedCGColor::srgb(0.5, 0.5, 0.5, 0.25), 0.0);
                appkit::set_autoresizing(&line, appkit::RESIZE_WIDTH);
                appkit::add_subview(&card, &line);
            }
            let icon = appkit::new_image_view(top_rect(card_h, 12.0, top + 11.0, 20.0, 20.0));
            let img = kind.symbols().iter().find_map(|n| appkit::symbol(n));
            appkit::set_image_view_image(&icon, img.as_deref());
            appkit::set_content_tint(&icon, Some(&*colors.secondary));
            let title =
                appkit::new_label(kind.title(), &title_font, &colors.normal, appkit::ALIGN_LEFT, top_rect(card_h, 40.0, top + 6.0, 90.0, 17.0));
            let value = appkit::new_label(
                "--",
                &value_font,
                &colors.normal,
                appkit::ALIGN_RIGHT,
                top_rect(card_h, chart_x, top + 5.0, graph::SPARK_W, 17.0),
            );
            let detail = appkit::new_label(
                "",
                &detail_font,
                &colors.secondary,
                appkit::ALIGN_LEFT,
                top_rect(card_h, 40.0, top + 24.0, chart_x - 46.0, 15.0),
            );
            let chart = appkit::new_image_view(top_rect(card_h, chart_x, top + 23.0, graph::SPARK_W, graph::SPARK_H));
            appkit::set_autoresizing(&detail, appkit::RESIZE_WIDTH);
            appkit::set_autoresizing(&value, appkit::RESIZE_MIN_X);
            appkit::set_autoresizing(&chart, appkit::RESIZE_MIN_X);
            for v in [&icon, &title, &value, &detail, &chart] {
                appkit::add_subview(&card, v);
            }
            rows.push(Row { kind: *kind, value, detail, chart });
        }
        Self { view, rows, colors, net_history: RefCell::new(VecDeque::with_capacity(NET_HISTORY)) }
    }

    fn tone_color(&self, pct: f64) -> &Id {
        if pct >= 85.0 {
            &self.colors.crit
        } else if pct >= 70.0 {
            &self.colors.warn
        } else {
            &self.colors.normal
        }
    }

    fn set_chart(&self, row: &Row, img: Option<Id>) {
        appkit::set_image_view_image(&row.chart, img.as_deref());
    }

    /// 메뉴가 열려 있는 동안 1초마다 호출.
    pub fn update(&self, s: &State) {
        {
            let mut h = self.net_history.borrow_mut();
            if h.len() == NET_HISTORY {
                h.pop_front();
            }
            h.push_back(s.net.down_kb + s.net.up_kb);
        }
        let hist = |q: &VecDeque<f64>| q.iter().copied().collect::<Vec<f64>>();
        let temp = |t: f64| if t > 0.0 { format!("{t:.0}°C") } else { String::new() };

        for row in &self.rows {
            match row.kind {
                Kind::Cpu => {
                    appkit::set_label_text(&row.value, &format!("{:.0}%", s.cpu));
                    appkit::set_label_color(&row.value, self.tone_color(s.cpu));
                    let mut parts = vec![temp(s.thermal.cpu_temp)];
                    if let Some(f) = s.fans.first() {
                        parts.push((if crate::i18n::ko() { format!("팬 {} RPM", thousands(f.rpm.round().max(0.0) as u64)) } else { format!("Fan {} RPM", thousands(f.rpm.round().max(0.0) as u64)) }));
                    }
                    parts.retain(|p| !p.is_empty());
                    appkit::set_label_text(&row.detail, &parts.join(" · "));
                    let img = png_image(
                        graph::render_spark_png(&hist(&s.history.cpu), 100.0, graph::CPU_COLOR),
                        graph::SPARK_W,
                        graph::SPARK_H,
                    );
                    self.set_chart(row, img);
                }
                Kind::Gpu => {
                    let g = s.gpu.device as f64;
                    appkit::set_label_text(&row.value, &format!("{g:.0}%"));
                    appkit::set_label_color(&row.value, self.tone_color(g));
                    let mut detail = format!("Renderer {}% · Tiler {}%", s.gpu.renderer, s.gpu.tiler);
                    let t = temp(s.thermal.gpu_temp);
                    if !t.is_empty() {
                        detail = format!("{t} · {detail}");
                    }
                    appkit::set_label_text(&row.detail, &detail);
                    let img = png_image(
                        graph::render_spark_png(&hist(&s.history.gpu), 100.0, graph::GPU_COLOR),
                        graph::SPARK_W,
                        graph::SPARK_H,
                    );
                    self.set_chart(row, img);
                }
                Kind::Mem => {
                    appkit::set_label_text(&row.value, &format!("{:.0}%", s.mem));
                    appkit::set_label_color(&row.value, self.tone_color(s.mem));
                    appkit::set_label_text(&row.detail, crate::i18n::t("최근 1분", "Last minute"));
                    let img = png_image(
                        graph::render_spark_png(&hist(&s.history.mem), 100.0, graph::MEM_COLOR),
                        graph::SPARK_W,
                        graph::SPARK_H,
                    );
                    self.set_chart(row, img);
                }
                Kind::Disk => {
                    appkit::set_label_text(&row.value, &format!("{:.0}%", s.disk.pct));
                    appkit::set_label_color(&row.value, self.tone_color(s.disk.pct));
                    appkit::set_label_text(
                        &row.detail,
                        &format!("{:.0} / {:.0} GB", s.disk.used_gb, s.disk.total_gb),
                    );
                    let img = png_image(graph::render_bar_png(s.disk.pct, DISK_COLOR), graph::SPARK_W, graph::BAR_H);
                    self.set_chart(row, img);
                }
                Kind::Battery => match &s.bat {
                    Some(b) => {
                        let bolt = if b.plugged { "⚡\u{FE0E} " } else { "" };
                        appkit::set_label_text(&row.value, &format!("{bolt}{:.0}%", b.pct));
                        let color = if b.plugged && b.pct >= 80.0 {
                            &self.colors.good
                        } else if !b.plugged && b.pct <= 10.0 {
                            &self.colors.crit
                        } else if !b.plugged && b.pct <= 20.0 {
                            &self.colors.warn
                        } else {
                            &self.colors.normal
                        };
                        appkit::set_label_color(&row.value, color);
                        appkit::set_label_text(&row.detail, &b.remain);
                        let c = if !b.plugged && b.pct <= 20.0 { BAT_LOW_COLOR } else { BAT_COLOR };
                        let img = png_image(graph::render_bar_png(b.pct, c), graph::SPARK_W, graph::BAR_H);
                        self.set_chart(row, img);
                    }
                    None => {
                        appkit::set_label_text(&row.value, crate::i18n::t("없음", "None"));
                        appkit::set_label_color(&row.value, &self.colors.secondary);
                        appkit::set_label_text(&row.detail, crate::i18n::t("데스크톱 Mac", "Desktop Mac"));
                        self.set_chart(row, None);
                    }
                },
                Kind::Net => {
                    appkit::set_label_text(&row.value, &format!("↓ {}", rate(s.net.down_kb)));
                    appkit::set_label_color(&row.value, &self.colors.normal);
                    let iface = if s.net.iface.is_empty() { "-".to_string() } else { s.net.iface.clone() };
                    appkit::set_label_text(&row.detail, &format!("{iface} · ↑ {}", rate(s.net.up_kb)));
                    let h = hist(&self.net_history.borrow());
                    // 최대값 기준으로 그려 작은 트래픽도 모양이 보이게 (최소 눈금 50 KB/s)
                    let max = h.iter().copied().fold(50.0, f64::max);
                    let img = png_image(graph::render_spark_png(&h, max, NET_COLOR), graph::SPARK_W, graph::SPARK_H);
                    self.set_chart(row, img);
                }
            }
        }
    }

    /// 메뉴를 새로 열 때: 네트워크 그래프는 열려 있는 동안만 쌓이므로 비운다.
    pub fn reset(&self) {
        self.net_history.borrow_mut().clear();
    }
}
