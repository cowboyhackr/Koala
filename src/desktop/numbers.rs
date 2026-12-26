//! Number input behavior for the native settings forms.
use super::Desktop;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Range {
    pub min: u32,
    pub max: u32,
    scale: u32,
}
impl Desktop {
    pub(super) fn number_range(&self, key: &str) -> Option<Range> {
        let (min, max) = match key {
            "ctx" | "context_tokens" => (1024, 262144),
            "tool_limit" => (1, u32::MAX - 1),
            "record_limit" | "access_record_limit" => {
                (crate::contexts::MIN_TOKENS, crate::contexts::MAX_TOKENS)
            }
            "steps" | "minutes" => (1, u32::MAX),
            "repairs" | "unchanged" => (1, 20),
            "retries" => (0, 10),
            "delay" => (0, 60),
            "limit" if self.editing == "search_engine" => (1, 30),
            "limit" if self.editing == "search" => (1, 50),
            "google_seconds" | "tool_seconds" => (1, 300),
            "google_title" => (1, 1000),
            "google_help" => (1, 60),
            "google_snippet" => (0, 4000),
            "page_timeout" => (1, 1800),
            k if k
                .strip_prefix("cmd_timeout")
                .is_some_and(|s| s.parse::<usize>().is_ok()) =>
            {
                (1, 1800)
            }
            "passes" => (1, 5),
            _ => return None,
        };
        Some(Range {
            min,
            max,
            scale: if key == "delay" { 1000 } else { 1 },
        })
    }
}
impl Range {
    pub fn step(self) -> f64 {
        1.0 / self.scale as f64
    }
    pub fn change(self, raw: &str, increase: bool) -> Option<String> {
        let scale = self.scale as f64;
        let min = self.min as f64 * scale;
        let max = self.max as f64 * scale;
        let current = if raw.trim().is_empty() {
            0.
        } else {
            raw.trim().parse::<f64>().ok()?
        } * scale;
        if !current.is_finite() || increase && current >= max || !increase && current <= min {
            return None;
        }
        let next = if increase {
            (current + 1e-8).floor() + 1.
        } else {
            (current - 1e-8).ceil() - 1.
        };
        Some((next.clamp(min, max) / scale).to_string())
    }
}
