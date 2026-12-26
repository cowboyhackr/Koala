//! A single network crawl can run at a time. Keep timing across calls, but
//! never share addresses, page contents or permissions between owners.
use crate::{services, store::Result};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
pub(super) static LOCK: LazyLock<Mutex<Clock>> = LazyLock::new(Default::default);
#[derive(Default)]
pub(super) struct Clock(HashMap<String, Instant>);
impl Clock {
    fn wait_until(&mut self, origin: &str, delay: Duration, now: Instant) -> Instant {
        self.0.retain(|_, end| *end > now);
        let next = now + delay;
        self.0.get(origin).copied().unwrap_or(next).max(next)
    }
    fn finish(&mut self, origin: String, delay: Duration, status: u16, now: Instant) {
        let span = if matches!(status, 429 | 503) {
            Duration::from_secs(60)
        } else {
            delay.max(Duration::from_secs(1))
        };
        self.0.insert(origin, now + span);
    }
    pub(super) fn get<T>(
        &mut self,
        url: &str,
        delay: Duration,
        check: &mut impl FnMut() -> Result<()>,
        request: impl FnOnce() -> Result<(u16, T)>,
    ) -> Result<(u16, T)> {
        let origin = services::public_url(url)?.origin().ascii_serialization();
        let until = self.wait_until(&origin, delay, Instant::now());
        loop {
            check()?;
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(75)));
        }
        let reply = request();
        self.finish(
            origin,
            delay,
            reply.as_ref().map_or(0, |r| r.0),
            Instant::now(),
        );
        check()?;
        reply
    }
}
#[test]
fn keeps_site_delays_across_calls_and_stops_before_a_revoked_fetch() {
    let mut clock = Clock::default();
    let now = Instant::now();
    let second = Duration::from_secs(1);
    let site = "https://example.org";
    clock.finish(site.into(), second * 3, 200, now);
    assert_eq!(
        clock.wait_until(site, Duration::ZERO, now + second),
        now + second * 3
    );
    assert_eq!(
        clock.wait_until("https://example.net", Duration::ZERO, now + second),
        now + second
    );
    for status in [429, 503] {
        clock.finish(site.into(), second, status, now);
        assert_eq!(
            clock.wait_until(site, second, now + second),
            now + second * 60
        );
        assert_eq!(
            clock.wait_until(site, second, now + second * 61),
            now + second * 62
        );
    }
    assert_eq!(
        clock
            .get::<()>(
                site,
                Duration::ZERO,
                &mut || Err("Stopped.".into()),
                || panic!("cancelled")
            )
            .unwrap_err(),
        "Stopped."
    );
}
