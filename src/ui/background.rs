//! Soft ambient color blobs behind the app's glass surfaces.
//!
//! They are purely decorative: no input handlers, no hitboxes, and they sit
//! behind every interactive element. The composition is static so the app
//! stays GPU-idle when nothing changes (continuous repaints were crashing the
//! Wayland/GPU path on some machines). Blob positions are picked once per
//! launch from a time/pid seed.

use crate::ui::theme;
use gpui::{AnyElement, Size, div, linear_color_stop, linear_gradient, prelude::*, px, rgba, svg};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A blob layout pinned for the whole process, or `0` for a per-launch seed.
static PINNED_SEED: AtomicU64 = AtomicU64::new(0);

/// Place the blobs from a fixed seed instead of the launch seed.
///
/// The screenshot gate compares pixels run to run, so a layout that changes
/// with the clock and the pid would make every baseline stale. Screenshot
/// harnesses pin a seed; a normal launch keeps the per-launch layout.
pub fn pin_seed(seed: u64) {
    PINNED_SEED.store(seed.max(1), Ordering::Relaxed);
}

const BLOB_COUNT: usize = 4;

#[derive(Clone, Copy)]
struct Blob {
    x: f32,
    y: f32,
    size: f32,
    color: usize,
}

#[derive(Clone)]
pub struct AmbientBackground {
    blobs: [Blob; BLOB_COUNT],
}

/// Small xorshift PRNG so each launch places the blobs differently without a
/// new dependency.
struct LaunchRng(u64);

impl LaunchRng {
    fn from_launch() -> Self {
        let pinned = PINNED_SEED.load(Ordering::Relaxed);
        if pinned != 0 {
            return Self(pinned | 1);
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos() as u64);
        let seed = nanos ^ (u64::from(std::process::id()) << 32) ^ 0x9e37_79b9_7f4a_7c15;
        Self(seed | 1)
    }

    fn next_unit(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 40) as f32 / (1u32 << 24) as f32
    }

    /// Uniform position inside the safe band so a blob never sits off-screen.
    fn coordinate(&mut self) -> f32 {
        0.08 + self.next_unit() * 0.84
    }
}

impl Default for AmbientBackground {
    fn default() -> Self {
        let mut rng = LaunchRng::from_launch();
        let sizes = [0.82, 0.72, 0.78, 0.66];
        let blob = |size: f32, color: usize, rng: &mut LaunchRng| Blob {
            x: rng.coordinate(),
            y: rng.coordinate(),
            size,
            color,
        };
        Self {
            blobs: [
                blob(sizes[0], 0, &mut rng),
                blob(sizes[1], 1, &mut rng),
                blob(sizes[2], 2, &mut rng),
                blob(sizes[3], 3, &mut rng),
            ],
        }
    }
}

impl AmbientBackground {
    #[must_use]
    pub fn render(&self, viewport: Size<gpui::Pixels>) -> AnyElement {
        let width = viewport.width.as_f32().max(1.0);
        let height = viewport.height.as_f32().max(1.0);
        let min_side = width.min(height);
        let colors = theme::ambient_blob_colors();
        let mut layer = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(rgba(theme::ambient_wash()), 0.0),
                        linear_color_stop(rgba(0x0000_0000), 0.5),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(linear_gradient(
                        0.0,
                        linear_color_stop(rgba(theme::ambient_wash()), 0.0),
                        linear_color_stop(rgba(0x0000_0000), 0.45),
                    )),
            );
        for blob in &self.blobs {
            let size = (min_side * blob.size).clamp(220.0, 900.0);
            let x = blob.x * width - size / 2.0;
            let y = blob.y * height - size / 2.0;
            layer = layer.child(
                svg()
                    .path("icons/ambient-blob.svg")
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .size(px(size))
                    .text_color(rgba(colors[blob.color])),
            );
        }
        layer.into_any_element()
    }
}
