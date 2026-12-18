//! 메뉴 막대 고양이 애니메이션.
//!
//! 러너 이미지는 기본 고양이 또는 사용자가 넣은 PNG (`load_custom_frames`).
//!
//! 두 가지 방식을 화면 수에 따라 자동으로 고른다 (RunCatNeo 의 RunnerLayer 방식 참고).
//!
//! - **레이어 모드 (화면 1개)**: 상태 항목 버튼 위에 Core Animation 레이어를 얹고,
//!   키프레임 애니메이션으로 프레임을 돌린다. 속도는 레이어 speed 로만 바꾸므로
//!   메인 스레드는 1초에 한 번만 깨어난다. 매 프레임 아이콘 이미지를 바꾸면 메뉴 막대가
//!   상태 항목을 다시 캡처하느라 CPU 를 꽤 쓴다 (RunCatNeo 측정: 7~8% → 0.1%).
//! - **이미지 모드 (화면 2개 이상)**: 레이어 애니메이션은 활성 화면의 메뉴 막대에만 그려지고
//!   다른 화면에는 빈칸이 남기 때문에, 여러 화면일 때는 기존처럼 이미지를 바꿔 끼운다.

use std::cell::{Cell, RefCell};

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
    frames: RefCell<Vec<Id>>,
    placeholder: RefCell<Id>,
    icon_size: Cell<Size>,
    mode: Cell<Option<Mode>>,
    /// 레이어 모드: 색을 칠하는 컨테이너 레이어와, 고양이 모양(알파)으로 가리는 마스크 레이어
    tint_layer: Id,
    mask_layer: Id,
    dark: Cell<Option<bool>>,
    /// 상태 경고 색 (None = 메뉴 막대 기본색). 마지막으로 칠한 값과 비교해 바뀔 때만 다시 칠한다.
    tint: Cell<Option<(f64, f64, f64)>>,
    painted_tint: Cell<Option<Option<(f64, f64, f64)>>>,
    speed: Cell<f32>,
    frame_idx: Cell<usize>,
}

fn frames_size(frames: &[Id]) -> Size {
    frames.first().map(|f| appkit::image_size(f)).unwrap_or(Size { width: 27.0, height: 16.0 })
}

impl Runner {
    /// 러너 이미지를 바꾼다 (사용자 이미지 ↔ 기본 고양이). 현재 모드를 유지한 채 다시 시작한다.
    pub fn set_frames(&self, frames: Vec<Id>) {
        if frames.is_empty() {
            return;
        }
        let mode = self.mode.get();
        // 레이어 애니메이션을 걷어내고 (이미지 모드 정리와 같음)
        appkit::ca_without_actions(|| {
            appkit::layer_remove_all_animations(&self.mask_layer);
            appkit::layer_remove_from_superlayer(&self.tint_layer);
        });
        let size = frames_size(&frames);
        *self.frames.borrow_mut() = frames;
        *self.placeholder.borrow_mut() = appkit::blank_image(size);
        self.icon_size.set(size);
        self.frame_idx.set(0);
        self.mode.set(None);
        if let Some(mode) = mode {
            self.set_mode(mode);
        }
    }

    pub fn new(button: Id, frames: Vec<Id>) -> Self {
        let icon_size = frames_size(&frames);
        Self {
            placeholder: RefCell::new(appkit::blank_image(icon_size)),
            button,
            frames: RefCell::new(frames),
            icon_size: Cell::new(icon_size),
            mode: Cell::new(None),
            tint_layer: appkit::ca_layer(),
            mask_layer: appkit::ca_layer(),
            dark: Cell::new(None),
            tint: Cell::new(None),
            painted_tint: Cell::new(None),
            speed: Cell::new(1.0),
            frame_idx: Cell::new(0),
        }
    }

    pub fn mode(&self) -> Option<Mode> {
        self.mode.get()
    }

    /// 화면 수에 맞는 모드로 전환 (같으면 아무것도 안 함).
    pub fn set_mode(&self, mode: Mode) {
        if self.frames.borrow().is_empty() || self.mode.get() == Some(mode) {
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
        let frames = self.frames.borrow();
        let n = frames.len() as f64;
        appkit::ca_without_actions(|| {
            appkit::layer_set_contents_scale(&self.mask_layer, 2.0);
            appkit::layer_set_mask(&self.tint_layer, &self.mask_layer);
            // 이전 레이어 모드에서 남은 속도/정지 상태를 초기화
            appkit::layer_set_speed(&self.mask_layer, 1.0);
            appkit::layer_add_frame_animation(&self.mask_layer, &frames, n * BASE_FRAME_SECS);
            appkit::layer_add_sublayer(&host, &self.tint_layer);
        });
        // 버튼에는 폭만 차지하는 빈 이미지를 둔다.
        drop(frames);
        appkit::set_image(&self.button, &self.placeholder.borrow());
        self.dark.set(None);
        self.speed.set(1.0);
        self.update_layer_geometry();
    }

    fn enter_image_mode(&self) {
        appkit::ca_without_actions(|| {
            appkit::layer_remove_all_animations(&self.mask_layer);
            appkit::layer_remove_from_superlayer(&self.tint_layer);
        });
        let frames = self.frames.borrow();
        let idx = self.frame_idx.get() % frames.len().max(1);
        if let Some(f) = frames.get(idx) {
            appkit::set_image(&self.button, f);
        }
    }

    /// 레이어 위치(버튼 가운데)와 색(메뉴 막대 밝기)을 맞춘다. 1초마다 호출.
    fn update_layer_geometry(&self) {
        let bounds = appkit::view_bounds(&self.button);
        let s = self.icon_size.get();
        let frame = Rect {
            origin: Point {
                x: ((bounds.size.width - s.width) / 2.0).max(0.0).round(),
                y: ((bounds.size.height - s.height) / 2.0).max(0.0).round(),
            },
            size: s,
        };
        let dark = appkit::is_dark_appearance(&self.button);
        let tint = self.tint.get();
        let color_changed = self.dark.get() != Some(dark) || self.painted_tint.get() != Some(tint);
        appkit::ca_without_actions(|| {
            appkit::layer_set_frame(&self.tint_layer, frame);
            appkit::layer_set_frame(&self.mask_layer, Rect { origin: Point::default(), size: s });
            if color_changed {
                // 템플릿 아이콘과 같은 색: 어두운 메뉴 막대는 흰색, 밝으면 검정(약간 투명)
                let color = match tint {
                    Some((r, g, b)) => OwnedCGColor::srgb(r, g, b, 1.0),
                    None if dark => OwnedCGColor::srgb(1.0, 1.0, 1.0, 1.0),
                    None => OwnedCGColor::srgb(0.0, 0.0, 0.0, 0.85),
                };
                appkit::layer_set_background(&self.tint_layer, &color);
            }
        });
        self.dark.set(Some(dark));
        self.painted_tint.set(Some(tint));
    }

    /// 상태 경고 색 지정 (None = 기본). 레이어 모드는 다음 틱에, 이미지 모드는 바로 적용.
    pub fn set_tint(&self, tint: Option<(f64, f64, f64)>) {
        if self.tint.get() == tint {
            return;
        }
        self.tint.set(tint);
        let color = tint.map(|(r, g, b)| appkit::rgb(r, g, b));
        // 이미지 모드: 템플릿 이미지는 버튼의 contentTintColor 로 칠할 수 있다.
        appkit::set_content_tint(&self.button, color.as_deref());
        if self.mode.get() == Some(Mode::Layer) {
            self.update_layer_geometry();
        }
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
        let frames = self.frames.borrow();
        if self.mode.get() != Some(Mode::Image) || frames.is_empty() {
            return;
        }
        let idx = (self.frame_idx.get() + 1) % frames.len();
        self.frame_idx.set(idx);
        appkit::set_image(&self.button, &frames[idx]);
    }
}

// ── 사용자 러너 이미지 ─────────────────────────────────────────────────

/// 폴더를 만들고(안내문 포함) Finder 로 연다.
pub fn open_custom_folder() {
    if let Some(dir) = crate::common::prepare_custom_folder() {
        appkit::open_path(&dir);
    }
}

/// 사용자 폴더의 PNG 프레임을 이름 순으로 읽는다. 실패하면 사용자에게 보여 줄 이유.
pub fn load_custom_frames(height: f64) -> Result<Vec<Id>, String> {
    crate::common::load_custom_pngs(|bytes| appkit::image_from_png(bytes, None, Some(height), true))
}
