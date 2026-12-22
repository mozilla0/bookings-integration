//! Microsoft Graph mit Token der Managed Identity. Es gibt weder Secret noch Zertifikat.

use crate::App;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::Method;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub const ROLES: [&str; 2] = ["Bookings.Read.All", "BookingsAppointment.ReadWrite.All"];
const RESOURCE: &str = "https://graph.microsoft.com";

#[derive(Debug)]
pub struct Error {
    pub msg: String,
    /// Die Anfrage könnte trotz Fehler ausgeführt worden sein (Zeitüberschreitung, 5xx)
    pub unclear: bool,
}

impl Error {
    pub fn new(msg: impl Into<String>) -> Self {
        Error {
            msg: msg.into(),
            unclear: false,
        }
    }
}

/// Token vom Endpunkt der Managed Identity, bis fünf Minuten vor Ablauf zwischengespeichert
pub async fn token(app: &App) -> Result<String, Error> {
    let c = &app.cfg;
    let miss = c.missing(false);
    if !miss.is_empty() {
        return Err(Error::new(format!("Es fehlt: {}", miss.join(", "))));
    }
    if let Some((until, t)) = app.token.lock().unwrap().as_ref() {
        if Instant::now() < *until {
            return Ok(t.clone());
        }
    }
    let mut query = vec![("api-version", "2019-08-01"), ("resource", RESOURCE)];
    if !c.client_id.is_empty() {
        query.push(("client_id", c.client_id.as_str()));
    }
    let r = app
        .http
        .get(&c.identity_endpoint)
        .query(&query)
        .header("X-IDENTITY-HEADER", &c.identity_header)
        .send()
        .await
        .map_err(|e| {
            Error::new(format!(
                "Managed Identity nicht erreichbar: {}",
                e.without_url()
            ))
        })?;
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    let Some(t) = v["access_token"].as_str() else {
        let m = v["message"]
            .as_str()
            .or(v["error_description"].as_str())
            .unwrap_or("");
        return Err(Error::new(format!(
            "Kein Token von der Managed Identity ({status}): {m}"
        )));
    };
    // expires_on kommt als Text oder Zahl (Sekunden seit 1970)
    let expires = v["expires_on"]
        .as_i64()
        .or_else(|| v["expires_on"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0);
    let secs = (expires - chrono::Utc::now().timestamp() - 300).clamp(30, 86_400) as u64;
    *app.token.lock().unwrap() = Some((Instant::now() + Duration::from_secs(secs), t.to_string()));
    Ok(t.to_string())
}

/// Graph-Rechte, die im Token fehlen (nur für die Diagnose; None = Token nicht lesbar)
pub fn missing_roles(token: &str) -> Option<Vec<&'static str>> {
    let raw = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    let v: Value = serde_json::from_slice(&raw).ok()?;
    let has = v["roles"].as_array().cloned().unwrap_or_default();
    Some(
        ROLES
            .into_iter()
            .filter(|r| !has.iter().any(|h| h == r))
            .collect(),
    )
}

pub async fn call(
    app: &App,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, Error> {
    let tok = token(app).await?;
    let mut rq = app
        .http
        .request(method, format!("{}{path}", app.cfg.graph_base))
        .bearer_auth(tok);
    if let Some(b) = body {
        rq = rq.json(&b);
    }
    let r = rq.send().await.map_err(|e| Error {
        unclear: !e.is_connect(),
        msg: format!("Microsoft Graph nicht erreichbar: {}", e.without_url()),
    })?;
    let code = r.status().as_u16();
    let v: Value = r.json().await.unwrap_or(json!({}));
    if code < 300 {
        return Ok(v);
    }
    let m = v["error"]["message"].as_str().unwrap_or("");
    let msg = match code {
        401 | 403 => {
            *app.token.lock().unwrap() = None;
            format!(
                "Microsoft verweigert den Zugriff auf Bookings ({m}). Rechte der Managed Identity prüfen: {}",
                ROLES.join(", ")
            )
        }
        404 => format!("Buchungsseite, Dienst oder Person nicht gefunden ({m})"),
        _ => format!("Microsoft Graph {code}: {m}"),
    };
    Err(Error {
        msg,
        unclear: code >= 500,
    })
}

/// Pfad einer Buchungsseite, z. B. `/solutions/bookingBusinesses/Termine@example.com/services`
pub fn business_path(business: &str, rest: &str) -> String {
    format!("/solutions/bookingBusinesses/{}{rest}", enc(business))
}

pub fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'@' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rechte_im_token() {
        let t = |v: Value| format!("x.{}.y", URL_SAFE_NO_PAD.encode(v.to_string()));
        assert_eq!(
            missing_roles(&t(json!({"roles": ["Bookings.Read.All"]}))),
            Some(vec!["BookingsAppointment.ReadWrite.All"])
        );
        assert_eq!(missing_roles(&t(json!({}))).unwrap().len(), 2);
        assert_eq!(missing_roles("kein-jwt"), None);
    }
}
