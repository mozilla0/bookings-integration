//! Zeitangaben von Graph und freie Zeitfenster.

use chrono::{DateTime, Duration, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde_json::Value;

/// ISO-8601-Dauer wie PT30M, PT1H30M oder P1DT2H in Minuten
pub fn iso_minutes(d: &str) -> i64 {
    let (mut total, mut n, mut time) = (0, 0, false);
    for c in d.chars() {
        match c {
            '0'..='9' => n = (n * 10 + i64::from(c as u8 - b'0')).min(100_000),
            'T' => time = true,
            _ => {
                total += match (c, time) {
                    ('D', false) => n * 1440,
                    ('H', true) => n * 60,
                    ('M', true) => n,
                    _ => 0,
                };
                n = 0;
            }
        }
    }
    total
}

fn windows_zone(name: &str) -> Option<Tz> {
    use chrono_tz::{America, Europe};
    Some(match name {
        "w. europe standard time" => Europe::Berlin,
        "central europe standard time" => Europe::Budapest,
        "central european standard time" => Europe::Warsaw,
        "romance standard time" => Europe::Paris,
        "gmt standard time" => Europe::London,
        "gtb standard time" => Europe::Bucharest,
        "fle standard time" => Europe::Helsinki,
        "eastern standard time" => America::New_York,
        "central standard time" => America::Chicago,
        "mountain standard time" => America::Denver,
        "pacific standard time" => America::Los_Angeles,
        _ => return None,
    })
}

/// Abstand zu UTC ohne Sommerzeit, in Minuten
fn standard_offset(tz: Tz) -> i64 {
    [1, 7]
        .iter()
        .filter_map(|m| tz.with_ymd_and_hms(2026, *m, 1, 12, 0, 0).earliest())
        .map(|t| i64::from(t.offset().fix().local_minus_utc()) / 60)
        .min()
        .unwrap_or(0)
}

/// Zeitpunkt aus Graph `{dateTime, timeZone}`. Bookings nennt die Zone als IANA-Name, Windows-Name
/// oder Anzeigename («(UTC+01:00) Amsterdam, Berlin, Bern, …»). `home` ist die Zone der Buchungsseite.
pub fn parse_utc(v: &Value, home: Tz) -> Option<DateTime<Utc>> {
    let n = NaiveDateTime::parse_from_str(v["dateTime"].as_str()?.get(..19)?, "%Y-%m-%dT%H:%M:%S")
        .ok()?;
    let in_zone =
        |tz: Tz| -> Option<DateTime<Utc>> { Some(tz.from_local_datetime(&n).earliest()?.to_utc()) };
    let name = v["timeZone"].as_str().unwrap_or("UTC").trim();
    let low = name.to_lowercase();
    if low.is_empty() || low == "utc" || low.starts_with("(utc)") && low.contains("coordinated") {
        return Some(n.and_utc());
    }
    if let Some(tz) = name.parse::<Tz>().ok().or_else(|| windows_zone(&low)) {
        return in_zone(tz);
    }
    // Anzeigename: gleicher Abstand wie die Zone der Buchungsseite → diese Zone (mit Sommerzeit)
    let rest = low.strip_prefix("(utc")?;
    let minutes = if rest.starts_with(')') {
        0
    } else {
        let sign = match rest.get(..1)? {
            "+" => 1,
            "-" => -1,
            _ => return None,
        };
        let h: i64 = rest.get(1..3)?.parse().ok()?;
        let m: i64 = rest.get(4..6)?.parse().ok()?;
        sign * (h * 60 + m)
    };
    if minutes == standard_offset(home) {
        return in_zone(home);
    }
    Some(n.and_utc() - Duration::minutes(minutes))
}

/// Belegte Zeit einer Person, die Graph vielleicht noch nicht meldet
#[derive(Clone, Debug)]
pub struct Hold {
    pub staff: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub since: std::time::Instant,
}

/// Personen aus getStaffAvailability (`staffAvailabilityItem`, je nach Version `value`)
fn staff_items(avail: &Value) -> &[Value] {
    avail["staffAvailabilityItem"]
        .as_array()
        .or_else(|| avail["value"].as_array())
        .map_or(&[], Vec::as_slice)
}

fn availability(staff: &Value) -> &[Value] {
    staff["availabilityItems"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

/// Kurzbeschreibung der Antwort, wenn keine freien Zeiten herauskommen
pub fn summary(avail: &Value) -> String {
    let mut seen: Vec<String> = Vec::new();
    let mut n = 0;
    for it in staff_items(avail).iter().flat_map(availability) {
        n += 1;
        let k = format!(
            "{} / {}",
            it["status"].as_str().unwrap_or("?"),
            it["startDateTime"]["timeZone"].as_str().unwrap_or("?")
        );
        if !seen.contains(&k) && seen.len() < 6 {
            seen.push(k);
        }
    }
    if n == 0 {
        "keine Einträge (Geschäftszeiten und Arbeitszeiten der Person prüfen)".into()
    } else {
        format!("{n} Einträge, Status/Zeitzone: {}", seen.join("; "))
    }
}

/// Freie Termine: Intervalle «available» in Schritte der Termindauer teilen, an der vollen Stunde
/// ausgerichtet. Pro Zeitpunkt zählt die erste freie Person.
pub fn slots(
    avail: &Value,
    minutes: i64,
    from: DateTime<Utc>,
    until: DateTime<Utc>,
    home: Tz,
    holds: &[Hold],
) -> Vec<(DateTime<Utc>, String)> {
    let mut out = std::collections::BTreeMap::new();
    let (len, step) = (
        Duration::minutes(minutes),
        Duration::minutes(minutes.clamp(15, 240)),
    );
    for staff in staff_items(avail) {
        let id = staff["staffId"].as_str().unwrap_or("");
        for it in availability(staff) {
            if !it["status"]
                .as_str()
                .unwrap_or("")
                .eq_ignore_ascii_case("available")
            {
                continue;
            }
            let (Some(a), Some(b)) = (
                parse_utc(&it["startDateTime"], home),
                parse_utc(&it["endDateTime"], home),
            ) else {
                continue;
            };
            let mut t = a - Duration::minutes(i64::from(a.minute()));
            while t + len <= b.min(until) {
                let free = !holds
                    .iter()
                    .any(|h| h.staff == id && t < h.end && t + len > h.start);
                if t >= a && t >= from && free {
                    out.entry(t).or_insert_with(|| id.to_string());
                }
                t += step;
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Zurich;
    use serde_json::json;

    fn utc(dt: &str, tz: &str) -> Option<String> {
        parse_utc(&json!({"dateTime": dt, "timeZone": tz}), Zurich)
            .map(|t| t.format("%Y-%m-%dT%H:%M").to_string())
    }

    #[test]
    fn dauer() {
        for (d, m) in [
            ("PT30M", 30),
            ("PT1H", 60),
            ("PT1H30M", 90),
            ("P1DT2H", 1560),
            ("PT0S", 0),
            ("", 0),
        ] {
            assert_eq!(iso_minutes(d), m, "{d}");
        }
    }

    #[test]
    fn zeitzonen() {
        let some = |s: &str| Some(s.to_string());
        let cet = "(UTC+01:00) Amsterdam, Berlin, Bern, Rome, Stockholm, Vienna";
        assert_eq!(utc("2026-07-01T09:00:00", cet), some("2026-07-01T07:00"));
        assert_eq!(
            utc("2026-12-15T09:00:00.0000000", cet),
            some("2026-12-15T08:00")
        );
        assert_eq!(
            utc("2026-07-01T09:00:00", "W. Europe Standard Time"),
            some("2026-07-01T07:00")
        );
        assert_eq!(
            utc("2026-07-01T09:00:00", "Europe/Helsinki"),
            some("2026-07-01T06:00")
        );
        assert_eq!(
            utc("2026-07-01T09:00:00", "GMT Standard Time"),
            some("2026-07-01T08:00")
        );
        assert_eq!(
            utc(
                "2026-01-24T08:00:00",
                "(UTC-08:00) Pacific Time (US & Canada)"
            ),
            some("2026-01-24T16:00")
        );
        assert_eq!(
            utc("2026-12-15T09:00:00", "(UTC) Coordinated Universal Time"),
            some("2026-12-15T09:00")
        );
        assert_eq!(utc("2026-12-15T09:00:00", "UTC"), some("2026-12-15T09:00"));
        assert_eq!(utc("2026-12-15T09:00:00", "Unbekannt"), None);
        assert_eq!(utc("kaputt", "UTC"), None);
    }

    #[test]
    fn zeitfenster() {
        let iv = |s: &str, a: &str, b: &str| {
            json!({"status": s,
                "startDateTime": {"dateTime": format!("2026-12-15T{a}:00"), "timeZone": "UTC"},
                "endDateTime": {"dateTime": format!("2026-12-15T{b}:00"), "timeZone": "UTC"}})
        };
        let av = json!({"staffAvailabilityItem": [
            {"staffId": "a", "availabilityItems": [iv("Available", "08:10", "10:00"), iv("Busy", "10:00", "11:00")]},
            {"staffId": "b", "availabilityItems": [iv("available", "09:00", "10:30")]}]});
        let (from, until) = (
            "2026-12-15T00:00:00Z".parse().unwrap(),
            "2026-12-16T00:00:00Z".parse().unwrap(),
        );
        let show = |holds: &[Hold]| -> Vec<String> {
            slots(&av, 30, from, until, Zurich, holds)
                .iter()
                .map(|(t, s)| format!("{}{s}", t.format("%H:%M")))
                .collect()
        };
        assert_eq!(show(&[]), ["08:30a", "09:00a", "09:30a", "10:00b"]);
        // gesperrte Zeit von a: b übernimmt 09:00, 08:30 entfällt ganz
        let hold = |a: &str, b: &str| Hold {
            staff: "a".into(),
            start: format!("2026-12-15T{a}:00Z").parse().unwrap(),
            end: format!("2026-12-15T{b}:00Z").parse().unwrap(),
            since: std::time::Instant::now(),
        };
        assert_eq!(
            show(&[hold("08:30", "09:30")]),
            ["09:00b", "09:30a", "10:00b"]
        );
    }
}
