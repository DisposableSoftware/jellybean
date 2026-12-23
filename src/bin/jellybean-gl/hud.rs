//! The debug HUD (`GL-19`): frame times, size, renderer and decoder on screen, and one line
//! of the same numbers appended to `gl-perf.log` when the app exits.

use crate::gfx::{Gfx, Rect};
use crate::text::Text;
use crate::theme::*;
use std::collections::VecDeque;
use std::time::Instant;

const WINDOW: usize = 120;
/// A longer gap than this is the app idling, not a frame that took long.
const IDLE_MS: f32 = 100.0;

pub struct Hud {
    pub on: bool,
    recent: VecDeque<f32>,
    intervals: Vec<f32>,
    cpu: Vec<f32>,
    pub renderer: String,
    pub rss_kb: u64,
    pub hwdec: String,
    last_rss: Instant,
    started: Instant,
}

/// The `p`-th percentile (0 to 100) of unsorted values, 0 when there are none.
pub fn percentile(values: &[f32], p: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(f32::total_cmp);
    let i = ((v.len() as f32 * p / 100.0).ceil() as usize).clamp(1, v.len()) - 1;
    v[i]
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4)
}

impl Hud {
    pub fn new(renderer: String) -> Self {
        Self {
            on: std::env::var_os("JELLYBEAN_GL_HUD").is_some(),
            recent: VecDeque::new(),
            intervals: Vec::new(),
            cpu: Vec::new(),
            renderer,
            rss_kb: rss_kb(),
            hwdec: String::new(),
            last_rss: Instant::now(),
            started: Instant::now(),
        }
    }

    pub fn record(&mut self, interval_ms: f32, cpu_ms: f32) {
        self.cpu.push(cpu_ms);
        if interval_ms < IDLE_MS {
            self.intervals.push(interval_ms);
            self.recent.push_back(interval_ms);
            if self.recent.len() > WINDOW {
                self.recent.pop_front();
            }
        }
        if self.last_rss.elapsed().as_millis() > 1000 {
            self.last_rss = Instant::now();
            self.rss_kb = rss_kb();
        }
    }

    pub fn lines(&self, size: (i32, i32), scale: f32) -> Vec<String> {
        let r: Vec<f32> = self.recent.iter().copied().collect();
        let p50 = percentile(&r, 50.0);
        let fps = if p50 > 0.0 { 1000.0 / p50 } else { 0.0 };
        vec![
            format!(
                "{fps:.0} fps   frame p50 {p50:.1} ms   p95 {:.1} ms",
                percentile(&r, 95.0)
            ),
            format!("{}x{} px   UI scale {scale:.2}", size.0, size.1),
            self.renderer.clone(),
            format!(
                "decoder: {}   RSS {} MB",
                if self.hwdec.is_empty() {
                    "-"
                } else {
                    &self.hwdec
                },
                self.rss_kb / 1024
            ),
        ]
    }

    /// One line for `gl-perf.log`.
    pub fn summary(&self, size: (i32, i32), scale: f32, when: &str) -> String {
        format!(
            "{when} version={} renderer=\"{}\" size={}x{} scale={scale:.2} seconds={:.0} frames={} interval_p50={:.2} interval_p95={:.2} interval_max={:.2} cpu_p50={:.2} cpu_p95={:.2} cpu_max={:.2} hwdec={} rss_mb={}",
            env!("CARGO_PKG_VERSION"),
            self.renderer,
            size.0,
            size.1,
            self.started.elapsed().as_secs_f32(),
            self.intervals.len(),
            percentile(&self.intervals, 50.0),
            percentile(&self.intervals, 95.0),
            percentile(&self.intervals, 100.0),
            percentile(&self.cpu, 50.0),
            percentile(&self.cpu, 95.0),
            percentile(&self.cpu, 100.0),
            if self.hwdec.is_empty() {
                "none"
            } else {
                &self.hwdec
            },
            rss_kb() / 1024
        )
    }

    pub fn frames(&self) -> usize {
        self.intervals.len()
    }

    pub fn draw(&self, g: &mut Gfx, t: &mut Text, s: f32, size: (i32, i32)) {
        if !self.on {
            return;
        }
        let lines = self.lines(size, s);
        let shaped: Vec<_> = lines
            .iter()
            .map(|l| t.shape(l, 18.0 * s, 700, None, 1))
            .collect();
        let w = shaped.iter().map(|x| x.width).fold(0.0, f32::max) + 24.0 * s;
        let h = shaped.len() as f32 * 23.0 * s + 16.0 * s;
        let r = Rect::new(16.0 * s, 16.0 * s, w, h);
        g.rrect(r, 10.0 * s, alpha(MANTLE, 0.88), Some((2.0 * s, SURFACE1)));
        for (i, sh) in shaped.iter().enumerate() {
            t.draw(
                g,
                sh,
                r.x + 12.0 * s,
                r.y + 8.0 * s + i as f32 * 23.0 * s,
                TEXT,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_pick_the_value_at_the_rank() {
        let v: Vec<f32> = (1..=100).map(|x| x as f32).collect();
        assert_eq!(percentile(&v, 50.0), 50.0);
        assert_eq!(percentile(&v, 95.0), 95.0);
        assert_eq!(percentile(&v, 100.0), 100.0);
        assert_eq!(percentile(&[], 50.0), 0.0);
        assert_eq!(percentile(&[7.0], 95.0), 7.0);
    }

    #[test]
    fn idle_gaps_are_not_frames_and_the_window_is_bounded() {
        let mut h = Hud::new("R".into());
        h.record(16.7, 1.0);
        h.record(900.0, 1.0);
        assert_eq!(h.frames(), 1);
        for _ in 0..500 {
            h.record(16.0, 1.0);
        }
        assert_eq!(h.recent.len(), WINDOW);
        let l = h.lines((1280, 720), 1.0);
        assert!(l[0].starts_with("62 fps"), "{}", l[0]);
        assert!(h.summary((1280, 720), 1.0, "t").contains("frames=501"));
    }
}
