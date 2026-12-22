//! AI 서비스 표식 아이콘 (메뉴 항목용, 16pt).
//!
//! 각 서비스의 대표 로고 모양을 단순화해 직접 그린 것이다 (로고 파일을 가져오지 않음).
//! - Claude: 주황색 방사형 별 (Anthropic/Claude 의 "spark" 모양)
//! - Codex : OpenAI 꽃 매듭 모양을 6장 꽃잎 고리로 단순화 (템플릿: 다크 모드에서 흰색)
//! - Cursor: 세 면 정육면체 + 커서 화살표 면 (템플릿)

use std::f32::consts::PI;

use tiny_skia::{BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// 그리는 픽셀 크기 (16pt × 2배 Retina)
const PX: u32 = 32;
const C: f32 = PX as f32 / 2.0;

fn paint(r: u8, g: u8, b: u8, a: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(r, g, b, a);
    p.anti_alias = true;
    p
}

/// Claude: 중심에서 뻗는 12개의 굵은 살 (길이를 조금씩 달리해 손으로 그린 느낌)
fn claude(pm: &mut Pixmap) {
    let p = paint(217, 119, 87, 255); // #D97757
    let lens = [13.5_f32, 11.0, 13.0, 10.5, 13.5, 11.5, 12.5, 10.5, 13.5, 11.0, 12.5, 11.5];
    let stroke = Stroke { width: 3.2, line_cap: LineCap::Round, ..Default::default() };
    for (i, len) in lens.iter().enumerate() {
        let a = i as f32 * PI / 6.0 + 0.12;
        let mut pb = PathBuilder::new();
        pb.move_to(C + a.cos() * 2.0, C + a.sin() * 2.0);
        pb.line_to(C + a.cos() * len, C + a.sin() * len);
        if let Some(path) = pb.finish() {
            pm.stroke_path(&path, &p, &stroke, Transform::identity(), None);
        }
    }
    // 가운데를 채워 살들이 한 덩어리로 보이게
    if let Some(dot) = PathBuilder::from_circle(C, C, 3.4) {
        pm.fill_path(&dot, &p, FillRule::Winding, Transform::identity(), None);
    }
}

/// Codex (OpenAI): 중심을 감싸며 60° 씩 돌아가는 둥근 꽃잎 6장의 고리
fn codex(pm: &mut Pixmap) {
    let p = paint(0, 0, 0, 255);
    let stroke = Stroke { width: 1.8, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
    for i in 0..6 {
        // 꽃잎: 중심에서 조금 떨어진 곳의 세로 캡슐을 i*60° 회전
        let mut pb = PathBuilder::new();
        let (w, top, bottom) = (4.2_f32, -12.5_f32, -1.5_f32);
        pb.move_to(-w, bottom);
        pb.line_to(-w, top + w);
        pb.quad_to(-w, top, 0.0, top);
        pb.quad_to(w, top, w, top + w);
        pb.line_to(w, bottom);
        let Some(path) = pb.finish() else { continue };
        let t = Transform::from_rotate(i as f32 * 60.0 + 30.0).post_translate(C, C);
        pm.stroke_path(&path, &p, &stroke, t, None);
    }
}

/// Cursor: 세 면의 밝기가 다른 정육면체(육각형) + 위에서 오른쪽 아래로 뚫린 커서 화살표 면.
/// 템플릿 이미지라 밝기는 투명도로 표현하고, 화살표 면은 지워서 비운다.
fn cursor(pm: &mut Pixmap) {
    let r = 13.5_f32;
    let v: Vec<(f32, f32)> = (0..6)
        .map(|i| {
            let a = (i as f32 * 60.0 - 90.0).to_radians();
            (C + a.cos() * r, C + a.sin() * r)
        })
        .collect();
    let c = (C, C);
    let mut poly = |pts: &[(f32, f32)], p: &Paint| {
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for q in &pts[1..] {
            pb.line_to(q.0, q.1);
        }
        pb.close();
        if let Some(path) = pb.finish() {
            pm.fill_path(&path, p, FillRule::Winding, Transform::identity(), None);
        }
    };
    poly(&[v[5], v[0], v[1], c], &paint(0, 0, 0, 130)); // 윗면
    poly(&[v[1], v[2], v[3], c], &paint(0, 0, 0, 200)); // 오른쪽 면
    poly(&[v[3], v[4], v[5], c], &paint(0, 0, 0, 255)); // 왼쪽 면
    let mut clear = paint(0, 0, 0, 255);
    clear.blend_mode = BlendMode::Clear;
    poly(&[v[0], c, v[2]], &clear); // 커서 화살표
}

/// 서비스 이름 → (PNG, 템플릿 여부). 모르는 이름이면 None.
pub fn png(provider: &str) -> Option<(Vec<u8>, bool)> {
    let mut pm = Pixmap::new(PX, PX)?;
    let template = match provider {
        "Claude" | "Claude Desktop" => {
            claude(&mut pm);
            false
        }
        "Codex" => {
            codex(&mut pm);
            true
        }
        "Cursor" => {
            cursor(&mut pm);
            true
        }
        _ => return None,
    };
    Some((pm.encode_png().ok()?, template))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_known_providers() {
        for name in ["Claude", "Codex", "Cursor"] {
            let (bytes, _) = png(name).expect(name);
            assert!(bytes.starts_with(b"\x89PNG"));
        }
        assert!(png("Other").is_none());
    }
}
