//! A provider's HTTP status affects only this session, owner and search tool.
//! Never inspect returned text to decide if a provider is throttling.
use crate::{
    engine::version,
    store::{Chat, Result},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Default, Clone)]
pub struct Health {
    owner: String,
    state: Arc<Mutex<HashMap<String, Limit>>>,
}
#[derive(Clone, Copy, Default, PartialEq)]
struct Limit {
    failures: u32,
    throttled: bool,
    until: i64,
}
// Only local errors qualify. A provider's document is never an error string.
fn cooldown(error: &str) -> Option<bool> {
    if error == "The search provider requires verification." {
        return Some(false);
    }
    let (code, _) = error.strip_prefix("HTTP ")?.split_once('.')?;
    match code.parse::<u16>().ok()? {
        429 => Some(true),
        202 | 403 | 408 | 500..=599 => Some(false),
        _ => None,
    }
}
fn message(limit: Limit) -> String {
    let date = OffsetDateTime::from_unix_timestamp(limit.until)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_else(|| "the provider cooldown".into());
    let reason = if limit.throttled {
        "Search rate limit"
    } else {
        "Search unavailable"
    };
    format!("{reason}. Retry after {date} or choose a different enabled source.")
}
impl Health {
    pub fn scoped(&self, c: &Chat) -> Self {
        let owner = if c.agent.is_empty() {
            format!("chat/{}", c.id)
        } else {
            format!("agent/{}", c.agent)
        };
        Self {
            owner: version(&owner),
            state: self.state.clone(),
        }
    }
    fn key(&self, engine: Option<&str>) -> String {
        version(&format!(
            "{}:{:?}",
            self.owner,
            engine.map(str::to_ascii_lowercase)
        ))
    }
    pub fn available(&self, engine: Option<&str>) -> bool {
        self.state.lock().is_ok_and(|state| {
            state
                .get(&self.key(engine))
                .is_none_or(|l| l.until <= OffsetDateTime::now_utc().unix_timestamp())
        })
    }
    // None is Search Google. A configured engine called Google is a separate tool.
    pub fn request<T>(&self, engine: Option<&str>, run: impl FnOnce() -> Result<T>) -> Result<T> {
        self.timed(engine, || OffsetDateTime::now_utc().unix_timestamp(), run)
    }
    fn timed<T>(
        &self,
        engine: Option<&str>,
        now: impl Fn() -> i64,
        run: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let key = self.key(engine);
        let lock = || self.state.lock().map_err(|_| "Search timing unavailable.");
        let previous = lock()?.get(&key).copied();
        if let Some(l) = previous
            && l.until > now()
        {
            return Err(message(l));
        }
        let response = run();
        if let Err(error) = &response
            && let Some(throttled) = cooldown(error)
        {
            let mut state = lock()?;
            let l = state.entry(key).or_default();
            l.throttled = throttled;
            l.failures = (l.failures + 1).min(5);
            l.until = now() + (60_i64 << (l.failures - 1)).min(900);
            return Err(format!("{error} {}", message(*l)));
        }
        if response.is_ok() && previous.is_some() {
            let mut state = lock()?;
            if state.get(&key).copied() == previous {
                state.remove(&key);
            }
        }
        response
    }
}

#[test]
fn owner_provider_and_tool_are_independent_and_recovery_resets_delay() {
    let shared = Health::default();
    let a = shared.scoped(&Chat {
        agent: "one".into(),
        id: "run".into(),
        ..Default::default()
    });
    let b = shared.scoped(&Chat {
        agent: "one".into(),
        id: "next".into(),
        ..Default::default()
    });
    let other = shared.scoped(&Chat {
        id: "one".into(),
        ..Default::default()
    });
    let mut t = 0;
    for seconds in [60, 120, 240, 480, 900, 900] {
        let err = a
            .timed::<()>(
                Some("Google"),
                || t,
                || Err("HTTP 429. Too many requests.".into()),
            )
            .unwrap_err();
        if t == 0 {
            assert!(err.contains("1970-01-01T00:01:00Z"))
        }
        t += seconds;
        assert!(
            b.timed::<()>(Some("GOOGLE"), || t - 1, || panic!())
                .unwrap_err()
                .contains("Retry after")
        );
        for (who, engine) in [(&other, Some("Google")), (&b, None), (&a, Some("Other"))] {
            who.timed(engine, || t - 1, || Ok("HTTP 429.")).unwrap();
        }
    }
    b.timed(Some("Google"), || t, || Ok(Vec::<String>::new()))
        .unwrap();
    a.timed::<()>(Some("Google"), || t, || Err("HTTP 429.".into()))
        .unwrap_err();
    a.timed(Some("Google"), || t + 60, || Ok(())).unwrap();
}

#[test]
fn a_changed_query_cannot_bypass_a_rate_limit() {
    let grants = crate::capabilities::Grants {
        engines: crate::search::defaults(),
        ..Default::default()
    };
    let mut input =
        serde_json::json!({"tool":"search_engine","engine":"DuckDuckGo","query":"first"});
    let err = crate::search::lookup(&grants, &input, |_| {
        Err("HTTP 429. Too many requests.".into())
    })
    .unwrap_err();
    assert!(err.contains("Retry after"));
    input["query"] = "second".into();
    input["engine"] = "duckduckgo".into();
    assert!(
        crate::search::lookup(&grants, &input, |_| panic!())
            .unwrap_err()
            .contains("Retry after")
    );
}

#[test]
fn unavailable_search_does_not_repeat_requests_or_hide_other_engines() {
    for status in [202, 403, 408, 503] {
        let mut scope = crate::store::Scope {
            tools: vec!["search_engine".into()],
            ..Default::default()
        };
        scope.grants.engines = crate::search::defaults();
        let health = &scope.grants.search_health;
        let e = Some("DuckDuckGo");
        let error = health
            .request(e, || {
                crate::services::search_response(status, b"untrusted body")
            })
            .unwrap_err();
        assert!(
            error.contains(&format!("HTTP {status}."))
                && !error.contains("rate limit")
                && !error.contains("body")
        );
        assert!(!health.available(e));
        assert!(health.request::<()>(e, || panic!()).is_err());
        let choices = crate::research_guide::assignment::choices(&scope);
        assert!(!choices.contains("DuckDuckGo") && choices.contains("Brave"));
        health
            .timed(
                e,
                || i64::MAX,
                || crate::services::search_response(200, b"HTTP 429."),
            )
            .unwrap();
        assert!(health.available(e));
        health
            .request(e, || crate::services::search_response(404, b""))
            .unwrap_err();
        assert!(health.available(e));
    }
}
