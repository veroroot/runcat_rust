//! CPU/GPU 히스토리 스파크라인을 PNG 로 렌더링 (원본의 Pillow HistoryGraph 대응).
//! 범례(CPU/GPU)는 이미지 대신 별도의 색상 메뉴 항목으로 표시한다.

use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::state::History;

/// 메뉴에 표시되는 크기 (pt). 실제 픽셀은 Retina 대응으로 2배.
pub const GRAPH_W: f64 = 260.0;
pub const GRAPH_H: f64 = 44.0;
const SCALE: f32 = 2.0;

pub const CPU_COLOR: (u8, u8, u8) = (59, 153, 252); // 파랑
pub const GPU_COLOR: (u8, u8, u8) = (50, 215, 115); // 초록
pub const MEM_COLOR: (u8, u8, u8) = (191, 90, 242); // 보라

fn paint(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(r, g, b, a);
    p.anti_alias = true;
    p
}

fn rounded_rect(pb: &mut PathBuilder, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.quad_to(x1, y0, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.quad_to(x1, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.quad_to(x0, y1, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.quad_to(x0, y0, x0 + r, y0);
    pb.close();
}

pub fn render_png(history: &History) -> Option<Vec<u8>> {
    let w = (GRAPH_W as f32 * SCALE) as u32;
    let h = (GRAPH_H as f32 * SCALE) as u32;
    let mut pm = Pixmap::new(w, h)?;
    let (wf, hf) = (w as f32, h as f32);
    let pad = 8.0_f32;
    let gw = wf - pad * 2.0;
    let gh = hf - pad * 2.0;
    let id = Transform::identity();

    // 배경
    let mut pb = PathBuilder::new();
    rounded_rect(&mut pb, pad, pad, wf - pad, hf - pad, 6.0 * SCALE);
    if let Some(bg) = pb.finish() {
        pm.fill_path(&bg, &paint(0, 0, 0, 18), FillRule::Winding, id, None);
    }

    // 25/50/75% 가이드라인
    let grid = Stroke { width: 1.0, ..Default::default() };
    for pct in [25.0_f32, 50.0, 75.0] {
        let y = hf - pad - gh * pct / 100.0;
        let mut pb = PathBuilder::new();
        pb.move_to(pad, y);
        pb.line_to(wf - pad, y);
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint(128, 128, 128, 50), &grid, id, None);
        }
    }

    let line = Stroke { width: 3.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    let mut draw = |values: &std::collections::VecDeque<f64>, (r, g, b): (u8, u8, u8)| {
        let n = values.len();
        if n < 2 {
            return;
        }
        let mut pb = PathBuilder::new();
        for (i, v) in values.iter().enumerate() {
            let x = pad + gw * i as f32 / (n - 1) as f32;
            let y = hf - pad - gh * (v.clamp(0.0, 100.0) as f32) / 100.0;
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(p) = pb.finish() {
            pm.stroke_path(&p, &paint(r, g, b, 220), &line, id, None);
        }
    };
    // 메모리 → GPU → CPU 순으로 그려 CPU 가 맨 위에 오게 한다.
    draw(&history.mem, MEM_COLOR);
    draw(&history.gpu, GPU_COLOR);
    draw(&history.cpu, CPU_COLOR);

    pm.encode_png().ok()
}

/// AI 사용량 추이 미니 그래프 크기 (pt)
pub const TREND_W: f64 = 200.0;
pub const TREND_H: f64 = 22.0;
/// 표시 구간 (초)
pub const TREND_SPAN: i64 = 5 * 3600;

/// AI 한도 사용률 추이 (최근 5시간). 기록이 2개 미만이면 None.
/// x 축은 시간(오른쪽 끝 = 지금), y 축은 0~100%. 80% 선을 옅게 그린다.
pub fn render_trend_png(points: &[(i64, f64)], now: i64, color: (u8, u8, u8)) -> Option<Vec<u8>> {
    let pts: Vec<(i64, f64)> = points.iter().copied().filter(|(t, _)| now - t <= TREND_SPAN).collect();
    if pts.len() < 2 {
        return None;
    }
    let w = (TREND_W as f32 * SCALE) as u32;
    let h = (TREND_H as f32 * SCALE) as u32;
    let mut pm = Pixmap::new(w, h)?;
    let (wf, hf) = (w as f32, h as f32);
    let (padx, pady) = (6.0_f32, 4.0_f32);
    let (gw, gh) = (wf - padx * 2.0, hf - pady * 2.0);
    let id = Transform::identity();

    let mut pb = PathBuilder::new();
    rounded_rect(&mut pb, padx, pady - 2.0, wf - padx, hf - pady + 2.0, 4.0 * SCALE);
    if let Some(bg) = pb.finish() {
        pm.fill_path(&bg, &paint(0, 0, 0, 14), FillRule::Winding, id, None);
    }

    let xy = |t: i64, p: f64| {
        let x = padx + gw * (1.0 - (now - t) as f32 / TREND_SPAN as f32);
        let y = hf - pady - gh * (p.clamp(0.0, 100.0) as f32) / 100.0;
        (x, y)
    };

    // 80% 기준선
    let (_, y80) = xy(now, 80.0);
    let mut pb = PathBuilder::new();
    pb.move_to(padx, y80);
    pb.line_to(wf - padx, y80);
    if let Some(p) = pb.finish() {
        pm.stroke_path(&p, &paint(230, 120, 30, 90), &Stroke { width: 1.0, ..Default::default() }, id, None);
    }

    // 면 채우기 + 선
    let (r, g, b) = color;
    let mut line = PathBuilder::new();
    let mut area = PathBuilder::new();
    let (x0, _) = xy(pts[0].0, pts[0].1);
    area.move_to(x0, hf - pady);
    for (i, &(t, p)) in pts.iter().enumerate() {
        let (x, y) = xy(t, p);
        if i == 0 {
            line.move_to(x, y);
        } else {
            line.line_to(x, y);
        }
        area.line_to(x, y);
    }
    let (xn, _) = xy(pts[pts.len() - 1].0, 0.0);
    area.line_to(xn, hf - pady);
    area.close();
    if let Some(p) = area.finish() {
        pm.fill_path(&p, &paint(r, g, b, 60), FillRule::Winding, id, None);
    }
    if let Some(p) = line.finish() {
        let s = Stroke { width: 2.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(r, g, b, 230), &s, id, None);
    }
    pm.encode_png().ok()
}

/// 대시보드 미니 그래프 크기 (pt)
pub const SPARK_W: f64 = 110.0;
pub const SPARK_H: f64 = 18.0;
pub const BAR_H: f64 = 8.0;

/// 대시보드 행의 미니 그래프: 면을 옅게 채운 선. `max` 는 y 축 최댓값 (사용률이면 100).
pub fn render_spark_png(values: &[f64], max: f64, color: (u8, u8, u8)) -> Option<Vec<u8>> {
    if values.len() < 2 || max <= 0.0 {
        return None;
    }
    let w = (SPARK_W as f32 * SCALE) as u32;
    let h = (SPARK_H as f32 * SCALE) as u32;
    let mut pm = Pixmap::new(w, h)?;
    let (wf, hf) = (w as f32, h as f32);
    let pad = 2.0_f32;
    let n = values.len();
    let pt = |i: usize, v: f64| {
        let x = wf * i as f32 / (n - 1) as f32;
        let y = hf - pad - (hf - pad * 2.0) * (v / max).clamp(0.0, 1.0) as f32;
        (x, y)
    };
    let mut line = PathBuilder::new();
    let mut area = PathBuilder::new();
    area.move_to(0.0, hf);
    for (i, v) in values.iter().enumerate() {
        let (x, y) = pt(i, *v);
        if i == 0 {
            line.move_to(x, y);
        } else {
            line.line_to(x, y);
        }
        area.line_to(x, y);
    }
    area.line_to(wf, hf);
    area.close();
    let (r, g, b) = color;
    let id = Transform::identity();
    if let Some(p) = area.finish() {
        pm.fill_path(&p, &paint(r, g, b, 70), FillRule::Winding, id, None);
    }
    if let Some(p) = line.finish() {
        let s = Stroke { width: 2.0, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
        pm.stroke_path(&p, &paint(r, g, b, 235), &s, id, None);
    }
    pm.encode_png().ok()
}

/// 대시보드 행의 막대: 둥근 회색 바탕 위에 사용률만큼 채운다.
pub fn render_bar_png(pct: f64, color: (u8, u8, u8)) -> Option<Vec<u8>> {
    let w = (SPARK_W as f32 * SCALE) as u32;
    let h = (BAR_H as f32 * SCALE) as u32;
    let mut pm = Pixmap::new(w, h)?;
    let (wf, hf) = (w as f32, h as f32);
    let r = hf / 2.0;
    let id = Transform::identity();
    let mut pb = PathBuilder::new();
    rounded_rect(&mut pb, 0.0, 0.0, wf, hf, r);
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &paint(128, 128, 128, 60), FillRule::Winding, id, None);
    }
    let fill_w = (wf * (pct / 100.0).clamp(0.0, 1.0) as f32).max(if pct > 0.0 { hf } else { 0.0 });
    if fill_w > 0.0 {
        let mut pb = PathBuilder::new();
        rounded_rect(&mut pb, 0.0, 0.0, fill_w, hf, r);
        if let Some(p) = pb.finish() {
            let (cr, cg, cb) = color;
            pm.fill_path(&p, &paint(cr, cg, cb, 235), FillRule::Winding, id, None);
        }
    }
    pm.encode_png().ok()
}

#[cfg(test)]
mod dashboard_graph_tests {
    use super::*;

    #[test]
    fn renders() {
        assert!(render_spark_png(&[1.0, 50.0, 20.0], 100.0, CPU_COLOR).is_some());
        assert!(render_spark_png(&[1.0], 100.0, CPU_COLOR).is_none());
        for pct in [0.0, 0.5, 50.0, 100.0, 150.0] {
            assert!(render_bar_png(pct, CPU_COLOR).is_some());
        }
    }
}
