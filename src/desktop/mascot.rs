use super::*;
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

// Each 40px pose has four transparent pixels of padding for motion.
const SIDE: u32 = 48;
const POSES: [&[u8]; 9] = [
    include_bytes!("../../platform/idle/pose-0000.png"),
    include_bytes!("../../platform/idle/pose-1000.png"),
    include_bytes!("../../platform/idle/pose-0100.png"),
    include_bytes!("../../platform/idle/pose-0200.png"),
    include_bytes!("../../platform/idle/pose-1010.png"),
    include_bytes!("../../platform/idle/pose-0201.png"),
    include_bytes!("../../platform/idle/pose-1202.png"),
    include_bytes!("../../platform/idle/pose-1214.png"),
    include_bytes!("../../platform/idle/pose-1204.png"),
];
// Pose index and hold time in milliseconds. Insert the yawn after the blink
// every ninth cycle, about once per minute while visible.
const IDLE: [(usize, u64); 12] = [
    (0, 1050),
    (1, 850),
    (0, 440),
    (2, 60),
    (3, 120),
    (2, 60),
    (0, 550),
    (1, 480),
    (4, 150),
    (1, 450),
    (0, 810),
    (1, 980),
];
const YAWN: [(usize, u64); 10] = [
    (2, 130),
    (5, 150),
    (6, 180),
    (7, 520),
    (8, 180),
    (6, 130),
    (5, 160),
    (3, 280),
    (2, 110),
    (0, 550),
];

#[derive(Default)]
pub(super) struct Mascot {
    cycle: usize,
    frame: usize,
    visible: Cell<bool>,
    scale: f32,
    timer: Option<gpui::Task<()>>,
    images: RefCell<HashMap<(usize, u32), Arc<RenderImage>>>,
}

impl Mascot {
    pub fn begin_render(&mut self, scale: f32) {
        self.visible.set(false);
        if self.scale != scale {
            self.images.get_mut().clear();
        }
        self.scale = scale;
    }

    fn sequence(&self) -> impl Iterator<Item = (usize, u64)> {
        let extra = if self.cycle == 8 { &YAWN[..] } else { &[] };
        IDLE[..7].iter().chain(extra).chain(&IDLE[7..]).copied()
    }

    pub fn sprite(&self, mobile: bool) -> Div {
        self.visible.set(true);
        let (pose, _) = self.sequence().nth(self.frame).unwrap();
        let zoom = f32::from(px(if mobile { 2. } else { 3. }));
        let factor = (zoom * self.scale).round().max(1.) as u32;
        let side = SIDE * factor;
        let image = self
            .images
            .borrow_mut()
            .entry((pose, factor))
            .or_insert_with(|| {
                let mut raw = image::load_from_memory(POSES[pose])
                    .expect("bundled idle pose")
                    .into_rgba8();
                for pixel in raw.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                let pixels =
                    image::imageops::resize(&raw, side, side, image::imageops::FilterType::Nearest);
                Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
            })
            .clone();
        div()
            .size(gpui::px(side as f32 / self.scale))
            .flex_none()
            .child(gpui::img(image).size_full())
    }

    pub fn pause(&mut self) {
        self.timer = None;
    }

    pub fn schedule(&mut self, active: bool, cx: &mut Context<Desktop>) {
        if !active || !self.visible.get() || cfg!(any(test, feature = "snapshots")) {
            self.pause();
            return;
        }
        if self.timer.is_some() {
            return;
        }
        let (_, delay) = self.sequence().nth(self.frame).unwrap();
        self.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = this.update(cx, |app, cx| {
                let mascot = &mut app.mascot;
                mascot.timer = None;
                mascot.frame += 1;
                if mascot.frame == mascot.sequence().count() {
                    mascot.frame = 0;
                    mascot.cycle = (mascot.cycle + 1) % 9;
                }
                cx.notify();
            });
        }));
    }
}
