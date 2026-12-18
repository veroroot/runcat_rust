//! 메뉴 막대 고양이 애니메이션.
//!
//! 두 가지 방식을 화면 수에 따라 자동으로 고른다 (RunCatNeo 의 RunnerLayer 방식 참고).
//!
//! - **레이어 모드 (화면 1개)**: 상태 항목 버튼 위에 Core Animation 레이어를 얹고,
//!   키프레임 애니메이션으로 프레임을 돌린다. 속도는 레이어 speed 로만 바꾸므로
//!   메인 스레드는 1초에 한 번만 깨어난다. 매 프레임 아이콘 이미지를 바꾸면 메뉴 막대가
//!   상태 항목을 다시 캡처하느라 CPU 를 꽤 쓴다 (RunCatNeo 측정: 7~8% → 0.1%).
//! - **이미지 모드 (화면 2개 이상)**: 레이어 애니메이션은 활성 화면의 메뉴 막대에만 그려지고
//!   다른 화면에는 빈칸이 남기 때문에, 여러 화면일 때는 기존처럼 이미지를 바꿔 끼운다.

use std::cell::Cell;

use crate::appkit::{self, Id, OwnedCGColor, Point, Rect, Size};

/// 속도 1.0 일 때 프레임 하나의 표시 시간(초). 애니메이션 간격 0.5 초와 같다.
const BASE_FRAME_SECS: f64 = 0.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Layer,
    Image,
}

pub struct Runner {
    button: Id,
    frames: Vec<Id>,
    placeholder: Id,
    icon_size: Size,
    mode: Cell<Option<Mode>>,
    /// 레이어 모드: 색을 칠하는 컨테이너 레이어와, 고양이 모양(알파)으로 가리는 마스크 레이어
    tint_layer: Id,
    mask_layer: Id,
    dark: Cell<Option<bool>>,
    speed: Cell<f32>,
    frame_idx: Cell<usize>,
}

impl Runner {
    pub fn new(button: Id, frames: Vec<Id>) -> Self {
        let icon_size = frames.first().map(|f| appkit::image_size(f)).unwrap_or(Size { width: 27.0, height: 16.0 });
        Self {
            placeholder: appkit::blank_image(icon_size),
            button,
            frames,
            icon_size,
            mode: Cell::new(None),
            tint_layer: appkit::ca_layer(),
            mask_layer: appkit::ca_layer(),
            dark: Cell::new(None),
            speed: Cell::new(1.0),
            frame_idx: Cell::new(0),
        }
    }

    pub fn mode(&self) -> Option<Mode> {
        self.mode.get()
    }

    /// 화면 수에 맞는 모드로 전환 (같으면 아무것도 안 함).
    pub fn set_mode(&self, mode: Mode) {
        if self.frames.is_empty() || self.mode.get() == Some(mode) {
            return;
        }
        match mode {
            Mode::Layer => self.enter_layer_mode(),
            Mode::Image => self.enter_image_mode(),
        }
        self.mode.set(Some(mode));
    }

    fn enter_layer_mode(&self) {
        let Some(host) = appkit::view_layer(&self.button) else {
            // 레이어를 얻을 수 없으면 이미지 모드로 남는다.
            self.enter_image_mode();
            return;
        };
        let n = self.frames.len() as f64;
        appkit::ca_without_actions(|| {
            appkit::layer_set_contents_scale(&self.mask_layer, 2.0);
            appkit::layer_set_mask(&self.tint_layer, &self.mask_layer);
            // 이전 레이어 모드에서 남은 속도/정지 상태를 초기화
            appkit::layer_set_speed(&self.mask_layer, 1.0);
            appkit::layer_add_frame_animation(&self.mask_layer, &self.frames, n * BASE_FRAME_SECS);
            appkit::layer_add_sublayer(&host, &self.tint_layer);
        });
        // 버튼에는 폭만 차지하는 빈 이미지를 둔다.
        appkit::set_image(&self.button, &self.placeholder);
        self.dark.set(None);
        self.speed.set(1.0);
        self.update_layer_geometry();
    }

    fn enter_image_mode(&self) {
        appkit::ca_without_actions(|| {
            appkit::layer_remove_all_animations(&self.mask_layer);
            appkit::layer_remove_from_superlayer(&self.tint_layer);
        });
        let idx = self.frame_idx.get() % self.frames.len().max(1);
        if let Some(f) = self.frames.get(idx) {
            appkit::set_image(&self.button, f);
        }
    }

    /// 레이어 위치(버튼 가운데)와 색(메뉴 막대 밝기)을 맞춘다. 1초마다 호출.
    fn update_layer_geometry(&self) {
        let bounds = appkit::view_bounds(&self.button);
        let s = self.icon_size;
        let frame = Rect {
            origin: Point {
                x: ((bounds.size.width - s.width) / 2.0).max(0.0).round(),
                y: ((bounds.size.height - s.height) / 2.0).max(0.0).round(),
            },
            size: s,
        };
        let dark = appkit::is_dark_appearance(&self.button);
        let color_changed = self.dark.get() != Some(dark);
        appkit::ca_without_actions(|| {
            appkit::layer_set_frame(&self.tint_layer, frame);
            appkit::layer_set_frame(&self.mask_layer, Rect { origin: Point::default(), size: s });
            if color_changed {
                // 템플릿 아이콘과 같은 색: 어두운 메뉴 막대는 흰색, 밝으면 검정(약간 투명)
                let color =
                    if dark { OwnedCGColor::srgb(1.0, 1.0, 1.0, 1.0) } else { OwnedCGColor::srgb(0.0, 0.0, 0.0, 0.85) };
                appkit::layer_set_background(&self.tint_layer, &color);
            }
        });
        self.dark.set(Some(dark));
    }

    /// 레이어 모드: 프레임 간격(초)에 맞춰 속도를 바꾼다. `None` 이면 멈춘다(화면 꺼짐).
    pub fn layer_tick(&self, frame_interval: Option<f64>) {
        if self.mode.get() != Some(Mode::Layer) {
            return;
        }
        self.update_layer_geometry();
        let speed = frame_interval.map_or(0.0, |i| (BASE_FRAME_SECS / i.max(0.01)) as f32);
        let prev = self.speed.get();
        // 1% 미만 변화는 무시 (불필요한 타이밍 재설정 방지)
        if (speed - prev).abs() > prev.abs() * 0.01 || (speed == 0.0) != (prev == 0.0) {
            appkit::ca_without_actions(|| appkit::layer_set_speed(&self.mask_layer, speed));
            self.speed.set(speed);
        }
    }

    /// 이미지 모드: 다음 프레임으로.
    pub fn next_frame(&self) {
        if self.mode.get() != Some(Mode::Image) || self.frames.is_empty() {
            return;
        }
        let idx = (self.frame_idx.get() + 1) % self.frames.len();
        self.frame_idx.set(idx);
        appkit::set_image(&self.button, &self.frames[idx]);
    }
}
