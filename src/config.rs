//! Einstellungen aus Umgebungsvariablen (auf Azure von `infra/app.bicep` gesetzt).

use chrono_tz::Tz;

/// Ein Dienst der Buchungsseite, z. B. «beratung» → ID des Dienstes in Bookings
#[derive(Clone, Debug)]
pub struct Service {
    /// Kurzname für die Website: `?service=beratung`
    pub key: String,
    pub id: String,
    /// Websites, die diesen Dienst im Browser abfragen und buchen dürfen
    pub origins: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub enabled: bool,
    /// Endpunkt und Kopfzeile der Managed Identity; beides setzt Azure selbst
    pub identity_endpoint: String,
    pub identity_header: String,
    /// Client-ID der benutzerzugewiesenen Identität; leer = systemzugewiesen
    pub client_id: String,
    pub business: String,
    pub services: Vec<Service>,
    pub staff: Vec<String>,
    pub timezone: Tz,
    pub lead_hours: i64,
    pub horizon_days: i64,
    pub port: u16,
    /// Eigene Proxys vor dem Azure-Ingress (z. B. Application Gateway); normalerweise leer
    pub trusted_proxies: Vec<String>,
    /// Datenschutzerklärung der Website; Pflicht, damit die Information nie vergessen geht
    pub privacy_url: String,
    /// Freiwillige Angaben, die angenommen werden (Standard: keine)
    pub fields: Vec<String>,
    /// Obergrenze für Buchungen pro Stunde über alle Besucher
    pub max_per_hour: usize,
    pub graph_base: String,
}

pub const OPTIONAL_FIELDS: [&str; 3] = ["company", "phone", "note"];

fn var(k: &str) -> String {
    std::env::var(k).unwrap_or_default().trim().to_string()
}

fn list(s: &str) -> Vec<String> {
    s.split([',', '\n', ' ', ';'])
        .map(|x| x.trim().trim_end_matches('/').to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

fn num(k: &str, default: i64, lo: i64, hi: i64) -> Result<i64, String> {
    let v = var(k);
    if v.is_empty() {
        return Ok(default);
    }
    match v.parse::<i64>() {
        Ok(n) if (lo..=hi).contains(&n) => Ok(n),
        _ => Err(format!("{k}: «{v}» – erlaubt ist {lo} bis {hi}")),
    }
}

fn key_ok(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 32
        && k.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Prüft eine Website-Herkunft wie `https://www.example.com` (ohne Pfad)
fn origin_ok(o: &str) -> bool {
    let local = ["http://localhost", "http://127.0.0.1"].iter().any(|p| {
        o.strip_prefix(p)
            .is_some_and(|r| r.is_empty() || r.starts_with(':'))
    });
    (o.starts_with("https://") || local) && o.matches('/').count() == 2 && !o.contains('*')
}

fn origins(k: &str) -> Result<Vec<String>, String> {
    let l = list(&var(k));
    match l.iter().find(|o| !origin_ok(o)) {
        Some(o) => Err(format!(
            "{k}: «{o}» – nur Herkunft wie https://www.example.com, ohne Pfad"
        )),
        None => Ok(l),
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let common = origins("BOOKING_ORIGINS")?;
        let mut services: Vec<Service> = Vec::new();
        for part in list(&var("BOOKING_SERVICES")) {
            let Some((key, id)) = part.split_once('=') else {
                return Err(format!(
                    "BOOKING_SERVICES: «{part}» – Form kurzname=ID, z. B. beratung=1a2b…"
                ));
            };
            let key = key.trim().to_lowercase();
            if !key_ok(&key) {
                return Err(format!(
                    "BOOKING_SERVICES: Kurzname «{key}» – nur a–z, 0–9 und -, höchstens 32 Zeichen"
                ));
            }
            if id.trim().is_empty() {
                return Err(format!("BOOKING_SERVICES: ID für «{key}» fehlt"));
            }
            if services.iter().any(|s| s.key == key) {
                return Err(format!("BOOKING_SERVICES: «{key}» doppelt"));
            }
            let own = origins(&format!(
                "BOOKING_ORIGINS_{}",
                key.to_uppercase().replace('-', "_")
            ))?;
            services.push(Service {
                key,
                id: id.trim().to_string(),
                origins: if own.is_empty() { common.clone() } else { own },
            });
        }
        let tz = match var("BOOKING_TIMEZONE") {
            t if t.is_empty() => "Europe/Zurich".to_string(),
            t => t,
        };
        let graph = var("GRAPH_BASE_URL");
        let privacy_url = var("BOOKING_PRIVACY_URL");
        if !privacy_url.is_empty() && !privacy_url.starts_with("https://") {
            return Err("BOOKING_PRIVACY_URL: nur eine Adresse mit https://".into());
        }
        let fields = list(&var("BOOKING_OPTIONAL_FIELDS").to_lowercase());
        if let Some(f) = fields
            .iter()
            .find(|f| !OPTIONAL_FIELDS.contains(&f.as_str()))
        {
            return Err(format!(
                "BOOKING_OPTIONAL_FIELDS: «{f}» – erlaubt sind {}",
                OPTIONAL_FIELDS.join(", ")
            ));
        }
        Ok(Config {
            enabled: !matches!(
                var("BOOKING_ENABLED").to_lowercase().as_str(),
                "0" | "false" | "nein" | "no" | "off"
            ),
            identity_endpoint: var("IDENTITY_ENDPOINT"),
            identity_header: var("IDENTITY_HEADER"),
            client_id: var("AZURE_CLIENT_ID"),
            business: var("BOOKING_BUSINESS_ID"),
            services,
            staff: list(&var("BOOKING_STAFF_IDS")),
            timezone: tz.parse().map_err(|_| {
                format!("BOOKING_TIMEZONE: «{tz}» ist keine IANA-Zeitzone wie Europe/Zurich")
            })?,
            lead_hours: num("BOOKING_LEAD_HOURS", 24, 0, 336)?,
            horizon_days: num("BOOKING_HORIZON_DAYS", 21, 1, 90)?,
            port: num("PORT", 8080, 1, 65535)? as u16,
            trusted_proxies: list(&var("TRUSTED_PROXIES")),
            privacy_url,
            fields,
            max_per_hour: num("BOOKING_MAX_PER_HOUR", 30, 1, 1000)? as usize,
            graph_base: if graph.is_empty() {
                "https://graph.microsoft.com/v1.0".into()
            } else {
                graph.trim_end_matches('/').to_string()
            },
        })
    }

    /// Dienst nach Kurzname; ohne Angabe der einzige Dienst
    pub fn service(&self, key: Option<&str>) -> Result<&Service, (u16, &'static str)> {
        let key = key
            .map(|k| k.trim().to_lowercase())
            .filter(|k| !k.is_empty());
        match (key, self.services.as_slice()) {
            (Some(k), all) => all
                .iter()
                .find(|s| s.key == k)
                .ok_or((404, "Diesen Dienst gibt es nicht.")),
            (None, [one]) => Ok(one),
            (None, []) => Err((503, "Termine können gerade nicht geladen werden.")),
            (None, _) => Err((400, "Bitte den Dienst angeben (?service=…).")),
        }
    }

    /// Alle Websites über alle Dienste (für Fehlermeldungen an den Browser)
    pub fn all_origins(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for o in self.services.iter().flat_map(|s| &s.origins) {
            if !v.contains(o) {
                v.push(o.clone());
            }
        }
        v
    }

    /// Was für den Betrieb fehlt (leer = vollständig)
    pub fn missing(&self, with_services: bool) -> Vec<&'static str> {
        let mut m = vec![];
        if self.identity_endpoint.is_empty() || self.identity_header.is_empty() {
            m.push("Managed Identity (IDENTITY_ENDPOINT und IDENTITY_HEADER setzt Azure)");
        }
        if with_services {
            if self.business.is_empty() {
                m.push("BOOKING_BUSINESS_ID");
            }
            if self.services.is_empty() {
                m.push("BOOKING_SERVICES");
            }
            if self.privacy_url.is_empty() {
                m.push("BOOKING_PRIVACY_URL");
            }
        }
        m
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample() -> Config {
        Config {
            enabled: true,
            identity_endpoint: String::new(),
            identity_header: "h".into(),
            client_id: "c".into(),
            business: "Termine@example.com".into(),
            services: vec![Service {
                key: "beratung".into(),
                id: "svc1".into(),
                origins: vec!["https://www.example.com".into()],
            }],
            staff: vec![],
            timezone: chrono_tz::Europe::Zurich,
            lead_hours: 0,
            horizon_days: 21,
            port: 0,
            trusted_proxies: vec![],
            privacy_url: "https://www.example.com/datenschutz".into(),
            fields: vec!["company".into()],
            max_per_hour: 30,
            graph_base: String::new(),
        }
    }

    #[test]
    fn herkunft() {
        assert!(origin_ok("https://www.example.com"));
        assert!(origin_ok("http://localhost:4321"));
        assert!(!origin_ok("http://localhost.example.com"));
        assert!(!origin_ok("https://example.com/kontakt"));
        assert!(!origin_ok("https://*.example.com"));
        assert!(!origin_ok("http://example.com"));
        assert_eq!(
            list("https://a.ch/, https://b.ch"),
            ["https://a.ch", "https://b.ch"]
        );
    }

    #[test]
    fn dienstwahl() {
        let mut c = sample();
        assert_eq!(c.service(None).unwrap().id, "svc1");
        c.services.push(Service {
            key: "support".into(),
            id: "svc2".into(),
            origins: vec![],
        });
        assert_eq!(c.service(None).unwrap_err().0, 400);
        assert_eq!(c.service(Some("SUPPORT")).unwrap().id, "svc2");
        assert_eq!(c.service(Some("x")).unwrap_err().0, 404);
    }
}
