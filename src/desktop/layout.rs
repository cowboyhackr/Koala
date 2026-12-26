use time::{OffsetDateTime, UtcOffset};
include!(concat!(env!("OUT_DIR"), "/icons.rs"));

pub fn timestamp(value: &serde_json::Value) -> String {
    let Some(ms) = value.as_i64() else {
        return String::new();
    };
    let Ok(t) = OffsetDateTime::from_unix_timestamp(ms / 1000) else {
        return String::new();
    };
    let t = t.to_offset(UtcOffset::local_offset_at(t).unwrap_or(UtcOffset::UTC));
    let month = &t.month().to_string()[..3];
    format!(
        "{month} {}, {} · {}:{:02} {}",
        t.day(),
        t.year(),
        (t.hour() + 11) % 12 + 1,
        t.minute(),
        if t.hour() < 12 { "AM" } else { "PM" }
    )
}
