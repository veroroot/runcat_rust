//! 트레이 아이콘 만들기: 러너 프레임(PNG, 가로로 긴 모양)을 정사각형 아이콘 크기에 맞춰
//! 가운데에 놓고, 모양(불투명한 부분)만 작업 표시줄 색 · 상태 색으로 칠한다.

use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

/// 아이콘 한 장의 RGBA (곱하지 않은 알파)
pub struct IconImage {
    pub rgba: Vec<u8>,
    pub size: u32,
}

pub fn decode(pngs: &[&[u8]]) -> Vec<Pixmap> {
    pngs.iter().filter_map(|p| Pixmap::decode_png(p).ok()).collect()
}

/// `frame` 을 size×size 에 맞춰 `color` 로 칠한다.
pub fn render(frame: &Pixmap, size: u32, color: (u8, u8, u8)) -> Option<IconImage> {
    let mut canvas = Pixmap::new(size, size)?;
    let (w, h) = (frame.width() as f32, frame.height() as f32);
    let scale = (size as f32 / w).min(size as f32 / h);
    let (dx, dy) = ((size as f32 - w * scale) / 2.0, (size as f32 - h * scale) / 2.0);
    let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..PixmapPaint::default() };
    canvas.draw_pixmap(0, 0, frame.as_ref(), &paint, Transform::from_row(scale, 0.0, 0.0, scale, dx, dy), None);

    // 알파만 남기고 색을 칠한다 (템플릿 이미지처럼).
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for px in canvas.pixels() {
        rgba.extend_from_slice(&[color.0, color.1, color.2, px.alpha()]);
    }
    Some(IconImage { rgba, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_square_icon() {
        let frames = decode(&crate::common::CAT_PNGS);
        assert_eq!(frames.len(), 5);
        let icon = render(&frames[0], 32, (255, 255, 255)).unwrap();
        assert_eq!(icon.rgba.len(), 32 * 32 * 4);
        assert!(icon.rgba.chunks(4).any(|p| p[3] > 0));
    }
}
