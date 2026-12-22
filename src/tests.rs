//! Ganzer Ablauf gegen eine nachgebaute Managed Identity und ein nachgebautes Microsoft Graph.

use super::*;
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    routing::post,
};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering::SeqCst};

#[derive(Clone, Default)]
struct Mock {
    tokens: Arc<AtomicUsize>,
    booked: Arc<Mutex<Vec<Value>>>,
    /// Status, mit dem das Anlegen fehlschlägt (0 = klappt)
    broken: Arc<AtomicU16>,
}

async fn run(r: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(l, r.into_make_service_with_connect_info::<SocketAddr>())
            .await
            .unwrap()
    });
    url
}

/// Graph meldet den Termin morgen 08:00–09:00 UTC immer als frei, auch nach einer Buchung
async fn setup() -> (String, Mock, App) {
    let mock = Mock::default();
    let day = (chrono::Utc::now() + chrono::Duration::days(1)).format("%Y-%m-%d");
    let at = |h: &str| json!({"dateTime": format!("{day}T{h}:00"), "timeZone": "UTC"});
    let avail = json!({"staffAvailabilityItem": [{"staffId": "raum", "availabilityItems": [
        {"status": "available", "startDateTime": at("08:00"), "endDateTime": at("09:00")}]}]});
    let base = "/v1.0/solutions/bookingBusinesses/{id}";
    let r = Router::new()
        .route(
            "/msi/token",
            get(
                |State(m): State<Mock>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move {
                    assert_eq!(h["x-identity-header"], "h");
                    assert_eq!(q["resource"], "https://graph.microsoft.com");
                    assert_eq!(q["client_id"], "c");
                    m.tokens.fetch_add(1, SeqCst);
                    let exp = chrono::Utc::now().timestamp() + 3600;
                    Json(json!({"access_token": "tok", "expires_on": exp.to_string()}))
                },
            ),
        )
        .route(
            &format!("{base}/services/svc1"),
            get(|h: HeaderMap| async move {
                assert_eq!(h["authorization"], "Bearer tok");
                Json(json!({"displayName": "Beratung", "defaultDuration": "PT30M", "staffMemberIds": ["raum"], "isLocationOnline": true}))
            }),
        )
        .route(
            &format!("{base}/getStaffAvailability"),
            post(move || async move { Json(avail) }),
        )
        .route(
            &format!("{base}/appointments"),
            post(|State(m): State<Mock>, Json(v): Json<Value>| async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let code = m.broken.load(SeqCst);
                if code > 0 {
                    return (StatusCode::from_u16(code).unwrap(), Json(json!({})));
                }
                m.booked.lock().unwrap().push(v);
                (StatusCode::CREATED, Json(json!({"id": "t1", "joinWebUrl": "https://example.com/j"})))
            }),
        )
        .with_state(mock.clone());
    let url = run(r).await;
    let mut cfg = config::tests::sample();
    cfg.identity_endpoint = format!("{url}/msi/token");
    cfg.graph_base = format!("{url}/v1.0");
    let app = App::new(cfg);
    let api = format!("{}/api/booking", run(router(app.clone())).await);
    (api, mock, app)
}

async fn starts(api: &str) -> Vec<String> {
    let v: Value = reqwest::get(api).await.unwrap().json().await.unwrap();
    assert!(
        !v.to_string().contains("raum"),
        "Personen-ID nach aussen: {v}"
    );
    let all = v["slots"].as_array().unwrap();
    all.iter()
        .map(|s| s["start"].as_str().unwrap().to_string())
        .collect()
}

async fn book(api: &str, start: &str, who: &str, origin: &str, trap: &str) -> (u16, Value) {
    let r = reqwest::Client::new()
        .post(api)
        .header("origin", origin)
        .header("x-forwarded-for", "9.9.9.9, 203.0.113.7")
        .json(&json!({"start": start, "name": "Max Muster", "email": format!("{who}@example.com"), "company": "Firma", "phone": "079", "website": trap}))
        .send()
        .await
        .unwrap();
    (r.status().as_u16(), r.json().await.unwrap())
}

const SITE: &str = "https://www.example.com";

#[tokio::test]
async fn gleichzeitig_nur_eine_buchung() {
    let (api, mock, _) = setup().await;
    let s = starts(&api).await;
    assert_eq!(s.len(), 2);
    let tries = (0..6).map(|i| {
        let (api, start) = (api.clone(), s[0].clone());
        tokio::spawn(async move { book(&api, &start, &format!("p{i}"), SITE, "").await.0 })
    });
    let mut codes = vec![];
    for t in tries.collect::<Vec<_>>() {
        codes.push(t.await.unwrap());
    }
    codes.sort();
    assert_eq!(codes, [200, 409, 409, 409, 409, 409]);
    let booked = mock.booked.lock().unwrap().clone();
    assert_eq!(booked.len(), 1);
    assert_eq!(booked[0]["staffMemberIds"], json!(["raum"]));
    assert_eq!(booked[0]["customers"][0]["notes"], "Firma: Firma");
    // Graph meldet die Zeit noch als frei, der Dienst zeigt sie trotzdem nicht mehr
    assert_eq!(starts(&api).await, s[1..]);
    assert_eq!(mock.tokens.load(SeqCst), 1, "Token wird wiederverwendet");
}

#[tokio::test]
async fn fehler_beim_anlegen() {
    let (api, mock, _) = setup().await;
    let s = starts(&api).await;
    // sicher abgelehnt: Zeit bleibt frei
    mock.broken.store(400, SeqCst);
    assert_eq!(book(&api, &s[0], "a", SITE, "").await.0, 502);
    assert_eq!(starts(&api).await, s);
    // unklar: Zeit bleibt vorerst gesperrt
    mock.broken.store(504, SeqCst);
    let (code, v) = book(&api, &s[0], "a", SITE, "").await;
    assert_eq!(code, 502);
    assert!(v["error"].as_str().unwrap().contains("unklar"));
    assert_eq!(starts(&api).await, s[1..]);
}

#[tokio::test]
async fn schutz() {
    let (api, mock, app) = setup().await;
    let s = starts(&api).await;
    assert_eq!(
        book(&api, &s[0], "a", "https://boese.example", "").await.0,
        403
    );
    assert_eq!(book(&api, &s[0], "a", SITE, "spam").await.0, 200);
    assert_eq!(
        book(&api, "2026-01-01T03:00:00Z", "a", SITE, "").await.0,
        409
    );
    assert_eq!(book(&api, &s[0], "a b", SITE, "").await.0, 400);
    assert!(mock.booked.lock().unwrap().is_empty());
    // gezählt wird die Adresse vom Ingress (vorne gefälscht), und zwar nicht im Klartext
    use std::hash::BuildHasher;
    let hits = app.hits.lock().unwrap();
    assert!(hits.contains_key(&app.salt.hash_one("try:203.0.113.7")));
    assert!(!hits.contains_key(&app.salt.hash_one("try:9.9.9.9")));
}

#[tokio::test]
async fn nur_mit_origin_und_json() {
    let (api, _, _) = setup().await;
    let c = reqwest::Client::new();
    let r = c.post(&api).json(&json!({})).send().await.unwrap();
    assert_eq!(r.status(), 403);
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    let r = c.post(&api).header("origin", SITE).body("{}").send();
    assert_eq!(r.await.unwrap().status(), 415);
}

#[tokio::test]
async fn datensparsam() {
    let (api, mock, _) = setup().await;
    let v: Value = reqwest::get(&api).await.unwrap().json().await.unwrap();
    assert_eq!(v["privacyUrl"], "https://www.example.com/datenschutz");
    assert_eq!(v["optionalFields"], json!(["company"]));
    let s = starts(&api).await;
    assert_eq!(book(&api, &s[0], "a", SITE, "").await.0, 200);
    let k = mock.booked.lock().unwrap()[0]["customers"][0].clone();
    // Telefon ist nicht freigegeben und kommt deshalb nie bei Microsoft an
    assert_eq!(k["phone"], "");
}

#[tokio::test]
async fn cors_nur_fuer_eingetragene() {
    let (api, _, _) = setup().await;
    let get = |o: &'static str| {
        reqwest::Client::new()
            .request(reqwest::Method::OPTIONS, &api)
            .header("origin", o)
            .send()
    };
    let h = "access-control-allow-origin";
    assert_eq!(get(SITE).await.unwrap().headers()[h], SITE);
    assert!(!get("https://boese.example")
        .await
        .unwrap()
        .headers()
        .contains_key(h));
}

#[tokio::test]
async fn selbsttest() {
    let (_, _, app) = setup().await;
    let (ok, lines) = diagnose(&app).await;
    assert!(ok, "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("2 freie Termine ab")),
        "{lines:?}"
    );
}
