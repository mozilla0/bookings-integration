//! Öffentliche Schnittstelle: freie Termine abfragen und buchen.

use crate::{
    config::Service,
    graph::{self, Error},
    net,
    time::{iso_minutes, slots, summary, Hold},
    App,
};
use axum::{
    body::Bytes,
    extract::{ConnectInfo, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use reqwest::Method;
use serde_json::{json, Value};
use std::{collections::HashMap, net::SocketAddr, time::Instant};

/// So lange bleibt ein gebuchter Termin gesperrt, auch wenn Graph ihn noch als frei meldet
const HOLD_SECS: u64 = 600;
const CACHE_SECS: u64 = 60;

/// Dienst mit seinen freien Terminen
#[derive(Clone, Debug)]
pub struct Offer {
    pub name: String,
    pub description: Option<String>,
    pub minutes: i64,
    pub online: bool,
    pub max_attendees: i64,
    /// Beginn und ID der freien Person (geht nie an die Website)
    pub slots: Vec<(DateTime<Utc>, String)>,
    pub diag: Option<String>,
}

fn iso(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn graph_time(t: DateTime<Utc>) -> Value {
    json!({"@odata.type": "#microsoft.graph.dateTimeTimeZone",
        "dateTime": t.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC"})
}

pub async fn load(app: &App, svc: &Service, fresh: bool) -> Result<Offer, Error> {
    if !fresh {
        if let Some((t, o)) = app.cache.lock().unwrap().get(&svc.key) {
            if t.elapsed().as_secs() < CACHE_SECS {
                return Ok(o.clone());
            }
        }
    }
    let c = &app.cfg;
    let miss = c.missing(true);
    if !miss.is_empty() {
        return Err(Error::new(format!("Es fehlt: {}", miss.join(", "))));
    }
    let path = graph::business_path(&c.business, &format!("/services/{}", graph::enc(&svc.id)));
    let info = graph::call(app, Method::GET, &path, None).await?;
    let minutes = iso_minutes(info["defaultDuration"].as_str().unwrap_or("PT30M")).max(5);
    let mut staff: Vec<String> = info["staffMemberIds"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    if !c.staff.is_empty() {
        staff.retain(|s| c.staff.contains(s));
    }
    if staff.is_empty() {
        return Err(Error::new(format!(
            "Dem Dienst «{}» ist keine Person zugewiesen",
            svc.key
        )));
    }
    let from = Utc::now() + Duration::hours(c.lead_hours);
    let until = Utc::now() + Duration::days(c.horizon_days);
    let avail = graph::call(
        app,
        Method::POST,
        &graph::business_path(&c.business, "/getStaffAvailability"),
        Some(json!({"staffIds": staff, "startDateTime": graph_time(from), "endDateTime": graph_time(until)})),
    )
    .await?;
    let holds = {
        let mut h = app.holds.lock().unwrap();
        h.retain(|x| x.since.elapsed().as_secs() < HOLD_SECS);
        h.clone()
    };
    let free = slots(&avail, minutes, from, until, c.timezone, &holds);
    let offer = Offer {
        name: info["displayName"].as_str().unwrap_or("").into(),
        description: info["description"]
            .as_str()
            .filter(|d| !d.is_empty())
            .map(String::from),
        minutes,
        online: info["isLocationOnline"].as_bool().unwrap_or(false),
        max_attendees: info["maximumAttendeesCount"].as_i64().unwrap_or(1),
        diag: free.is_empty().then(|| summary(&avail)),
        slots: free,
    };
    app.cache
        .lock()
        .unwrap()
        .insert(svc.key.clone(), (Instant::now(), offer.clone()));
    Ok(offer)
}

// ---------- Bremse (im Arbeitsspeicher, deshalb genau eine Instanz) ----------

/// Prüfsumme mit Zufallsschlüssel: IP- und E-Mail-Adressen stehen so nie im Klartext im Speicher
fn digest(app: &App, key: &str) -> u64 {
    use std::hash::BuildHasher;
    app.salt.hash_one(key)
}

/// Ist das Kontingent aufgebraucht?
fn exhausted(app: &App, key: &str, max: usize, secs: u64) -> bool {
    let m = app.hits.lock().unwrap();
    m.get(&digest(app, key))
        .is_some_and(|v| v.iter().filter(|t| t.elapsed().as_secs() < secs).count() >= max)
}

fn count(app: &App, key: &str) {
    let mut m = app.hits.lock().unwrap();
    m.entry(digest(app, key)).or_default().push(Instant::now());
}

fn allow(app: &App, key: &str, max: usize, secs: u64) -> bool {
    let ok = !exhausted(app, key, max, secs);
    if ok {
        count(app, key);
    }
    ok
}

/// Räumt Zähler auf: nichts bleibt länger als einen Tag
pub fn tidy(app: &App) {
    app.hits.lock().unwrap().retain(|_, v| {
        v.retain(|t| t.elapsed().as_secs() < 86_400);
        !v.is_empty()
    });
}

// ---------- Antworten ----------

fn matching<'a>(origins: &[String], h: &'a HeaderMap) -> Option<&'a HeaderValue> {
    let o = h.get(header::ORIGIN)?;
    let s = o.to_str().ok()?;
    origins
        .iter()
        .any(|x| x.eq_ignore_ascii_case(s))
        .then_some(o)
}

fn cors(origins: &[String], h: &HeaderMap, mut r: Response) -> Response {
    let hs = r.headers_mut();
    if let Some(o) = matching(origins, h) {
        hs.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, o.clone());
        for (k, v) in [
            (header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, OPTIONS"),
            (header::ACCESS_CONTROL_ALLOW_HEADERS, "Content-Type"),
            (header::ACCESS_CONTROL_MAX_AGE, "600"),
        ] {
            hs.insert(k, HeaderValue::from_static(v));
        }
    }
    hs.insert(header::VARY, HeaderValue::from_static("Origin"));
    hs.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn reply(origins: &[String], h: &HeaderMap, code: u16, v: Value) -> Response {
    let code = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    cors(origins, h, (code, Json(v)).into_response())
}

fn error(origins: &[String], h: &HeaderMap, code: u16, msg: &str) -> Response {
    reply(origins, h, code, json!({"error": msg}))
}

fn field_error(origins: &[String], h: &HeaderMap, code: u16, field: &str, msg: &str) -> Response {
    reply(origins, h, code, json!({"error": msg, "field": field}))
}

type Params = Query<HashMap<String, String>>;

fn ip_of(app: &App, h: &HeaderMap, peer: SocketAddr) -> String {
    // mehrere Kopfzeilen: die letzte stammt vom Ingress
    let fwd = h
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok());
    net::client_ip(fwd, &app.cfg.trusted_proxies, peer.ip())
}

/// OPTIONS – Vorabanfrage des Browsers (CORS)
pub async fn preflight(State(app): State<App>, q: Params, h: HeaderMap) -> Response {
    let origins = match app.cfg.service(q.get("service").map(String::as_str)) {
        Ok(s) => s.origins.clone(),
        Err(_) => app.cfg.all_origins(),
    };
    cors(&origins, &h, StatusCode::NO_CONTENT.into_response())
}

/// GET – Dienst und freie Termine
pub async fn list(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    q: Params,
    h: HeaderMap,
) -> Response {
    let svc = match app.cfg.service(q.get("service").map(String::as_str)) {
        Ok(s) => s,
        Err((code, e)) => return error(&app.cfg.all_origins(), &h, code, e),
    };
    let o = &svc.origins;
    if !app.cfg.enabled {
        return error(o, &h, 404, "Die Terminbuchung ist ausgeschaltet.");
    }
    if !allow(&app, &format!("list:{}", ip_of(&app, &h, peer)), 60, 600) {
        return error(
            o,
            &h,
            429,
            "Zu viele Anfragen. Bitte in einigen Minuten nochmals versuchen.",
        );
    }
    match load(&app, svc, false).await {
        Ok(v) => reply(
            o,
            &h,
            200,
            json!({
                "service": {"key": svc.key, "name": v.name, "minutes": v.minutes, "online": v.online, "description": v.description},
                "timeZone": app.cfg.timezone.name(),
                "privacyUrl": app.cfg.privacy_url,
                "optionalFields": app.cfg.fields,
                "slots": v.slots.iter().map(|(t, _)| json!({"start": iso(*t)})).collect::<Vec<_>>(),
            }),
        ),
        Err(e) => {
            tracing::warn!(dienst = %svc.key, "Termine laden: {}", e.msg);
            error(o, &h, 503, "Termine können gerade nicht geladen werden.")
        }
    }
}

fn clean(v: &Value, k: &str, max: usize) -> String {
    let s: String = v[k]
        .as_str()
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    s.trim().chars().take(max).collect()
}

fn mail_ok(x: &str) -> bool {
    let Some((user, domain)) = x.split_once('@') else {
        return false;
    };
    x.len() <= 254
        && !user.is_empty()
        && !x.contains(char::is_whitespace)
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

/// POST `{start, name, email, company, phone, note, website}` – Termin buchen
pub async fn book(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    q: Params,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    let svc = match app.cfg.service(q.get("service").map(String::as_str)) {
        Ok(s) => s,
        Err((code, e)) => return error(&app.cfg.all_origins(), &h, code, e),
    };
    let o = &svc.origins;
    if !app.cfg.enabled {
        return error(o, &h, 404, "Die Terminbuchung ist ausgeschaltet.");
    }
    // Origin ist Pflicht; JSON als Inhaltstyp erzwingt im Browser die Vorabanfrage (CORS)
    if matching(o, &h).is_none() {
        return error(
            o,
            &h,
            403,
            "Buchen ist von dieser Website aus nicht erlaubt.",
        );
    }
    let json_body = h
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
    if !json_body {
        return error(o, &h, 415, "Erwartet wird application/json.");
    }
    let ip = ip_of(&app, &h, peer);
    if !allow(&app, &format!("try:{ip}"), 40, 3600) {
        return error(
            o,
            &h,
            429,
            "Zu viele Anfragen. Bitte später nochmals versuchen.",
        );
    }
    let Ok(b) = serde_json::from_slice::<Value>(&body) else {
        return error(o, &h, 400, "Die Anfrage ist kein gültiges JSON.");
    };
    // Falle für Bots: Ist das versteckte Feld gefüllt, so tun, als ob gebucht wurde
    if !clean(&b, "website", 200).is_empty() {
        tracing::info!(dienst = %svc.key, "Bot-Falle ausgelöst");
        return reply(o, &h, 200, json!({"ok": true}));
    }
    let name = clean(&b, "name", 120);
    let email = clean(&b, "email", 300).to_lowercase();
    // Nicht freigegebene Angaben werden verworfen, bevor sie jemand sieht
    let optional = |k: &str, max| {
        if app.cfg.fields.iter().any(|f| f == k) {
            clean(&b, k, max)
        } else {
            String::new()
        }
    };
    let company = optional("company", 160);
    let phone = optional("phone", 40);
    let note = optional("note", 1000);
    if name.chars().count() < 2 {
        return field_error(o, &h, 400, "name", "Bitte den Namen angeben.");
    }
    if !mail_ok(&email) {
        return field_error(
            o,
            &h,
            400,
            "email",
            "Bitte eine gültige E-Mail-Adresse angeben.",
        );
    }
    let Ok(start) = DateTime::parse_from_rfc3339(b["start"].as_str().unwrap_or("")) else {
        return field_error(o, &h, 400, "start", "Bitte einen Termin wählen.");
    };
    let start = start.to_utc();
    let (by_ip, by_mail) = (format!("ok:{ip}"), format!("mail:{email}"));

    // Ab hier läuft immer nur eine Buchung: Prüfen, Sperren und Anlegen gehören zusammen.
    let wait = std::time::Duration::from_secs(25);
    let Ok(_one_at_a_time) = tokio::time::timeout(wait, app.booking.lock()).await else {
        return error(
            o,
            &h,
            503,
            "Im Moment wird viel gebucht. Bitte nochmals versuchen.",
        );
    };
    if exhausted(&app, "all", app.cfg.max_per_hour, 3600) {
        tracing::warn!("Obergrenze pro Stunde erreicht (BOOKING_MAX_PER_HOUR)");
        return error(
            o,
            &h,
            429,
            "Im Moment sind keine weiteren Buchungen möglich. Bitte später nochmals versuchen.",
        );
    }
    if exhausted(&app, &by_ip, 8, 3600) || exhausted(&app, &by_mail, 3, 86_400) {
        return error(
            o,
            &h,
            429,
            "Es wurden schon mehrere Termine gebucht. Bitte später nochmals versuchen.",
        );
    }
    let offer = match load(&app, svc, true).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(dienst = %svc.key, "Buchen: {}", e.msg);
            return error(o, &h, 503, "Der Termin kann gerade nicht gebucht werden.");
        }
    };
    let Some((_, staff)) = offer.slots.iter().find(|(t, _)| *t == start) else {
        return field_error(
            o,
            &h,
            409,
            "start",
            "Dieser Termin ist inzwischen vergeben. Bitte einen anderen wählen.",
        );
    };
    let end = start + Duration::minutes(offer.minutes);
    app.holds.lock().unwrap().push(Hold {
        staff: staff.clone(),
        start,
        end,
        since: Instant::now(),
    });
    let mut notes = vec![];
    if !company.is_empty() {
        notes.push(format!("Firma: {company}"));
    }
    if !note.is_empty() {
        notes.push(note);
    }
    let tz = app.cfg.timezone.name();
    let appointment = json!({
        "@odata.type": "#microsoft.graph.bookingAppointment",
        "serviceId": svc.id,
        "staffMemberIds": [staff],
        "customerTimeZone": tz,
        "startDateTime": graph_time(start),
        "endDateTime": graph_time(end),
        "isLocationOnline": offer.online,
        "optOutOfCustomerEmail": false,
        "serviceNotes": "Über die Website gebucht",
        "customers": [{
            "@odata.type": "#microsoft.graph.bookingCustomerInformation",
            "name": &name, "emailAddress": &email, "phone": phone,
            "notes": notes.join("\n"), "timeZone": tz,
        }],
    });
    let path = graph::business_path(&app.cfg.business, "/appointments");
    let result = graph::call(&app, Method::POST, &path, Some(appointment)).await;
    app.cache.lock().unwrap().clear();
    match result {
        Ok(r) => {
            count(&app, &by_ip);
            count(&app, &by_mail);
            count(&app, "all");
            // bewusst ohne Name, E-Mail und IP-Adresse
            tracing::info!(dienst = %svc.key, id = r["id"].as_str().unwrap_or(""), termin = %iso(start), "Termin gebucht");
            reply(
                o,
                &h,
                200,
                json!({"ok": true, "start": iso(start), "minutes": offer.minutes, "joinUrl": r["joinWebUrl"].as_str().unwrap_or("")}),
            )
        }
        Err(e) => {
            // Graph könnte Angaben in der Fehlermeldung wiederholen
            let msg = e.msg.replace(&email, "[E-Mail]").replace(&name, "[Name]");
            tracing::warn!(dienst = %svc.key, unklar = e.unclear, "Buchen: {msg}");
            if e.unclear {
                return error(
                    o,
                    &h,
                    502,
                    "Es ist unklar, ob der Termin gebucht wurde. Bitte zuerst prüfen, ob eine Bestätigung per E-Mail eingetroffen ist.",
                );
            }
            // sicher nicht gebucht: Zeit wieder freigeben
            app.holds.lock().unwrap().pop();
            error(o, &h, 502, "Der Termin konnte nicht gebucht werden.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email() {
        assert!(mail_ok("a@example.com"));
        for x in ["a@b", "a b@c.ch", "a@@c.ch", "@c.ch", "a@.ch", "a@c.", ""] {
            assert!(!mail_ok(x), "{x}");
        }
    }

    #[test]
    fn eingaben() {
        let v = json!({"n": " A\r\nB\u{0} ", "x": 5});
        assert_eq!(clean(&v, "n", 10), "A  B");
        assert_eq!(clean(&v, "n", 1), "A");
        assert_eq!(clean(&v, "x", 10), "");
    }
}
