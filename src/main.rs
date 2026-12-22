//! bookings-integration – freie Termine aus Microsoft Bookings auf der eigenen Website anzeigen und buchen.
//!
//! Läuft auf Azure und meldet sich ausschliesslich mit einer Managed Identity bei Microsoft Graph an.

mod booking;
mod config;
mod graph;
mod net;
mod time;

use axum::{extract::DefaultBodyLimit, http::StatusCode, routing::get, Json, Router};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HELP: &str = "
  (ohne)            Dienst starten
  check             Managed Identity, Rechte und Dienste prüfen, nächste freie Termine zeigen
  catalog [SEITE]   Buchungsseiten auflisten; mit SEITE: Dienste und Personen
  health            läuft der Dienst? (Exit-Code 0/1)

Einstellungen über Umgebungsvariablen, siehe README.md.";

type Cache = HashMap<String, (Instant, booking::Offer)>;

#[derive(Clone)]
pub struct App {
    pub cfg: Arc<config::Config>,
    pub http: reqwest::Client,
    pub hits: Arc<Mutex<HashMap<u64, Vec<Instant>>>>,
    /// Zufallsschlüssel für die Zähler, bei jedem Start neu
    pub salt: std::hash::RandomState,
    pub cache: Arc<Mutex<Cache>>,
    pub token: Arc<Mutex<Option<(Instant, String)>>>,
    pub holds: Arc<Mutex<Vec<time::Hold>>>,
    /// Schlange für Buchungen: immer nur eine aufs Mal
    pub booking: Arc<tokio::sync::Mutex<()>>,
}

impl App {
    fn new(cfg: config::Config) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("bookings-integration/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("HTTP-Client");
        App {
            cfg: Arc::new(cfg),
            http,
            hits: Default::default(),
            salt: Default::default(),
            cache: Default::default(),
            token: Default::default(),
            holds: Default::default(),
            booking: Default::default(),
        }
    }
}

fn router(app: App) -> Router {
    Router::new()
        .route(
            "/api/booking",
            get(booking::list)
                .post(booking::book)
                .options(booking::preflight),
        )
        .route(
            "/healthz",
            get(|| async { Json(json!({"ok": true, "version": VERSION})) }),
        )
        .fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "Nicht gefunden."})),
            )
        })
        .layer(axum::middleware::map_response(harden))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .with_state(app)
}

/// Kopfzeilen für alle Antworten: nichts einbetten, nichts erraten, nur HTTPS
async fn harden(mut r: axum::response::Response) -> axum::response::Response {
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("strict-transport-security", "max-age=31536000"),
        (
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'",
        ),
    ] {
        r.headers_mut()
            .insert(k, axum::http::HeaderValue::from_static(v));
    }
    r
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("Fehler: {msg}");
    std::process::exit(1)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map_or("serve", String::as_str);
    match cmd {
        "-V" | "--version" => return println!("bookings-integration {VERSION}"),
        "-h" | "--help" | "help" => return println!("bookings-integration {VERSION}\n{HELP}"),
        _ => {}
    }
    let cfg = config::Config::from_env().unwrap_or_else(|e| fail(e));
    match cmd {
        "serve" => serve(cfg).await,
        "health" => health(cfg.port).await,
        "check" => {
            let (ok, lines) = diagnose(&App::new(cfg)).await;
            println!("{}", lines.join("\n"));
            std::process::exit(if ok { 0 } else { 1 });
        }
        "catalog" => catalog(App::new(cfg), args.get(1)).await,
        other => fail(format!("unbekannter Befehl «{other}», siehe --help")),
    }
}

async fn serve(cfg: config::Config) {
    let filter =
        tracing_subscriber::EnvFilter::try_from_env("LOG").unwrap_or_else(|_| "info".into());
    let log = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(filter);
    if std::env::var("LOG_FORMAT").is_ok_and(|v| v == "json") {
        log.json().init();
    } else {
        log.init();
    }
    let addr = SocketAddr::from(([0, 0, 0, 0], cfg.port));
    if !cfg.enabled {
        tracing::warn!("BOOKING_ENABLED ist aus, die Buchung ist ausgeschaltet");
    }
    let app = App::new(cfg);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .unwrap_or_else(|e| fail(format!("{addr}: {e}")));
    tracing::info!("bookings-integration {VERSION} hört auf {addr}");
    // Selbsttest ins Log: zeigt fehlende Rechte, ohne in den Container zu müssen
    let probe = app.clone();
    tokio::spawn(async move {
        let (ok, lines) = diagnose(&probe).await;
        for l in lines {
            if ok {
                tracing::info!("Selbsttest: {l}");
            } else {
                tracing::error!("Selbsttest: {l}");
            }
        }
    });
    let cleaner = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(600)).await;
            booking::tidy(&cleaner);
        }
    });
    axum::serve(
        listener,
        router(app).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .unwrap_or_else(|e| fail(e));
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("wird beendet");
}

async fn health(port: u16) {
    let ok = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/healthz"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success());
    std::process::exit(if ok { 0 } else { 1 });
}

/// Prüft Identität, Rechte und Dienste. Rückgabe: alles in Ordnung? und die Zeilen dazu
async fn diagnose(app: &App) -> (bool, Vec<String>) {
    let c = &app.cfg;
    let miss = c.missing(true);
    if !miss.is_empty() {
        return (false, vec![format!("Es fehlt: {}", miss.join(", "))]);
    }
    let token = match graph::token(app).await {
        Ok(t) => t,
        Err(e) => return (false, vec![e.msg]),
    };
    let mut lines = vec!["Managed Identity: Token erhalten".to_string()];
    let mut ok = true;
    match graph::missing_roles(&token) {
        Some(m) if !m.is_empty() => {
            ok = false;
            lines.push(format!(
                "Graph-Rechte fehlen im Token: {} (scripts/Grant-GraphPermission.ps1; Azure behält Tokens bis zu 24 Stunden)",
                m.join(", ")
            ));
        }
        Some(_) => lines.push(format!("Graph-Rechte: {}", graph::ROLES.join(", "))),
        None => lines.push("Graph-Rechte: aus dem Token nicht lesbar".into()),
    }
    for svc in &c.services {
        let key = &svc.key;
        if svc.origins.is_empty() {
            lines.push(format!(
                "«{key}»: keine Website eingetragen (BOOKING_ORIGINS)"
            ));
        }
        match booking::load(app, svc, true).await {
            Ok(v) => {
                let next: Vec<String> = v
                    .slots
                    .iter()
                    .take(3)
                    .map(|(t, _)| {
                        t.with_timezone(&c.timezone)
                            .format("%d.%m.%Y %H:%M")
                            .to_string()
                    })
                    .collect();
                lines.push(format!(
                    "«{key}»: {} ({} Min.), {} freie Termine {}",
                    v.name,
                    v.minutes,
                    v.slots.len(),
                    v.diag.unwrap_or_else(|| format!("ab {}", next.join(", ")))
                ));
                if v.max_attendees > 1 {
                    ok = false;
                    lines.push(format!(
                        "«{key}»: maximale Teilnehmerzahl ist {}, unterstützt wird nur 1",
                        v.max_attendees
                    ));
                }
            }
            Err(e) => {
                ok = false;
                lines.push(format!("«{key}»: {}", e.msg));
            }
        }
    }
    (ok, lines)
}

async fn catalog(app: App, business: Option<&String>) {
    let get = |path: String| {
        let app = app.clone();
        async move {
            let v = graph::call(&app, reqwest::Method::GET, &path, None)
                .await
                .unwrap_or_else(|e| fail(e.msg));
            v["value"].as_array().cloned().unwrap_or_default()
        }
    };
    let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    let Some(id) = business else {
        println!("Buchungsseiten:");
        for b in get("/solutions/bookingBusinesses".into()).await {
            println!("  {}  {}", s(&b, "id"), s(&b, "displayName"));
        }
        return;
    };
    println!("Dienste:");
    for x in get(graph::business_path(id, "/services")).await {
        let min = time::iso_minutes(&s(&x, "defaultDuration"));
        println!("  {}  {} ({min} Min.)", s(&x, "id"), s(&x, "displayName"));
    }
    println!("Personen:");
    for x in get(graph::business_path(id, "/staffMembers")).await {
        println!(
            "  {}  {} <{}>",
            s(&x, "id"),
            s(&x, "displayName"),
            s(&x, "emailAddress")
        );
    }
}

#[cfg(test)]
mod tests;
