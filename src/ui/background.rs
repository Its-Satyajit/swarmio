//! Slow, soft ambient color blobs behind the app's glass surfaces.
//!
//! They are purely decorative: no input handlers, no hitboxes, and they sit
//! behind every interactive element. Motion is skipped when reduced motion is
//! requested, leaving a static composition of the same colors.

use crate::ui::theme;
use gpui::{AnyElement, Size, div, linear_color_stop, linear_gradient, prelude::*, px, rgba, svg};
use std::time::{Duration, Instant};

const BLOB_COUNT: usize = 4;

#[derive(Clone, Copy)]
struct Blob {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    phase: f32,
    speed: f32,
    size: f32,
    color: usize,
}

#[derive(Clone)]
pub struct AmbientBackground {
    blobs: [Blob; BLOB_COUNT],
    elapsed: f32,
    last_tick: Instant,
}

impl Default for AmbientBackground {
    fn default() -> Self {
        let blob = |x: f32, y: f32, phase: f32, speed: f32, size: f32, color: usize| Blob {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            phase,
            speed,
            size,
            color,
        };
        Self {
            blobs: [
                blob(0.16, 0.22, 0.2, 1.0, 0.82, 0),
                blob(0.82, 0.18, 1.8, 0.9, 0.72, 1),
                blob(0.76, 0.82, 3.1, 1.1, 0.78, 2),
                blob(0.22, 0.8, 4.2, 0.8, 0.66, 3),
            ],
            elapsed: 0.0,
            last_tick: Instant::now(),
        }
    }
}

impl AmbientBackground {
    /// Advance the blob simulation. Returns true while the backdrop needs
    /// another frame. Passing `animate = false` freezes it (reduced motion).
    pub fn tick(&mut self, animate: bool) -> bool {
        let now = Instant::now();
        if !animate {
            self.last_tick = now;
            return false;
        }
        let dt = now
            .saturating_duration_since(self.last_tick)
            .min(Duration::from_millis(200))
            .as_secs_f32();
        self.last_tick = now;
        if dt <= 0.0 {
            return true;
        }
        self.elapsed += dt;
        let time = self.elapsed;
        for blob in &mut self.blobs {
            // Long-period drift with a damped spring so the motion reads as
            // shifting color rather than a looped animation.
            let drift_x = 0.5 + 0.26 * (time * 0.018 * blob.speed + blob.phase).sin();
            let drift_y = 0.5 + 0.22 * (time * 0.015 * blob.speed + blob.phase * 1.4).cos();
            let target_x = drift_x.clamp(0.02, 0.98);
            let target_y = drift_y.clamp(0.02, 0.98);
            let stiffness = 0.22;
            let damping = 1.0;
            blob.vx += (target_x - blob.x) * stiffness * dt;
            blob.vy += (target_y - blob.y) * stiffness * dt;
            let decay = (1.0 - damping * dt).max(0.0);
            blob.vx *= decay;
            blob.vy *= decay;
            blob.x = (blob.x + blob.vx * dt).clamp(0.0, 1.0);
            blob.y = (blob.y + blob.vy * dt).clamp(0.0, 1.0);
        }
        true
    }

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
