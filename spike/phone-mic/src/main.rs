//! Fase 0: mobilmikrofon over lokalt nett.
//!
//! Frittstående testserver. Serverer en testside over HTTPS (7443) og en hjelpeside over
//! HTTP (7080), tar imot `PitchFrame`-pakker over to transporter og måler forsinkelse:
//!   (a) WebSocket (`wss://…/ws`)
//!   (b) `fetch`-POST (`/api/msg`) for pakker og Server-Sent Events (`/api/events`) tilbake
//! Ingen lyd går over nettet, bare tonehøydepakker.

mod cert;

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, post},
    Router,
};
use clap::Parser;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_stream::wrappers::UnboundedReceiverStream;

const INDEX_HTML: &str = include_str!("../static/index.html");
const HELP_HTML: &str = include_str!("../static/help.html");
const APP_JS: &str = include_str!("../static/app.js");
const WORKLET_JS: &str = include_str!("../static/pitch-worklet.js");

#[derive(Parser, Debug)]
#[command(about = "SalmeStar fase 0: test av mobilmikrofon over lokalt nett")]
struct Args {
    /// LAN-IP som skal stå i sertifikatet og i QR-koden. Standard: første private IPv4-adresse.
    #[arg(long)]
    ip: Option<IpAddr>,
    /// Ekte sertifikat (PEM, hele kjeden) for transport (c). Krever --key.
    #[arg(long, requires = "key")]
    cert: Option<PathBuf>,
    /// Privatnøkkel (PEM) til --cert.
    #[arg(long, requires = "cert")]
    key: Option<PathBuf>,
    /// Vertsnavn i ekte sertifikat, f.eks. salme.sundaysuite.app. Brukes i QR-kode og lenker.
    #[arg(long)]
    host: Option<String>,
    /// Mappe for det selvsignerte sertifikatet og nøkkelen. Standard: ~/.salmestar/spike-certs
    /// (utenfor repoet, så nøkkelen aldri havner i git).
    #[arg(long)]
    cert_dir: Option<PathBuf>,
    /// Lag nytt selvsignert sertifikat selv om det gamle passer.
    #[arg(long)]
    regenerate: bool,
    #[arg(long, default_value_t = 7443)]
    https_port: u16,
    #[arg(long, default_value_t = 7080)]
    http_port: u16,
    /// Skriv bare én sammendragslinje i sekundet per klient, ikke én linje per pakke.
    #[arg(long)]
    quiet: bool,
}

/// Samme form som `PitchFrame` i `crates/salmestar-protocol`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PitchFrame {
    player_id: String,
    t: f64,
    midi: Option<f32>,
    clarity: f32,
    rms: f32,
}

/// Mobil → vert. Samme `type`-merking som `ClientMessage`, med to tillegg for testen
/// (`hello` og `seq` i `frames`).
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum ClientMsg {
    Hello { ua: String, transport: String, sample_rate: Option<f64> },
    Ping { id: u32, client_sent: f64 },
    Frames { frames: Vec<PitchFrame>, seq: Option<u32> },
}

/// Vert → mobil.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum ServerMsg {
    Pong { id: u32, client_sent: f64, host_time: f64 },
    /// Kvittering per pakke. Forsinkelsene er vertens mottakstid minus `t` i pakken.
    Ack { seq: Option<u32>, count: usize, last_ms: f64, mean_ms: f64, max_ms: f64, host_time: f64 },
}

/// Fjerner kontrolltegn (ANSI-escapes, linjeskift, osv.) og kutter lengden på tekst fra klienter
/// før den skrives til terminalen, slik at en enhet på nettet ikke kan styre utskriften.
fn clean(s: &str, max: usize) -> String {
    s.chars().take(max).map(|c| if c.is_control() { '?' } else { c }).collect()
}

struct AppState {
    start: Instant,
    quiet: bool,
    /// SSE-kanaler per klient-id (transport b).
    sse: Mutex<HashMap<String, mpsc::UnboundedSender<String>>>,
    stats: Mutex<HashMap<String, Stats>>,
}

#[derive(Default)]
struct Stats {
    packets: u32,
    frames: u32,
    sum_ms: f64,
    max_ms: f64,
    last_print: Option<Instant>,
}

impl AppState {
    fn host_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// Felles behandling for begge transporter. Returnerer svarene som skal tilbake til klienten.
    fn handle(&self, label: &str, transport: &str, text: &str) -> Vec<String> {
        let msg: ClientMsg = match serde_json::from_str(text) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("[{label}] ugyldig melding ({}): {}", clean(&e.to_string(), 200), clean(text, 120));
                return vec![];
            }
        };
        let now = self.host_ms();
        match msg {
            ClientMsg::Hello { ua, transport: t, sample_rate } => {
                eprintln!(
                    "[{label}] KLIENT TILKOBLET via {}. Enhet: {}. Samplerate: {sample_rate:?}",
                    clean(&t, 80),
                    clean(&ua, 300)
                );
                vec![]
            }
            ClientMsg::Ping { id, client_sent } => {
                let m = ServerMsg::Pong { id, client_sent, host_time: now };
                vec![serde_json::to_string(&m).unwrap()]
            }
            ClientMsg::Frames { frames, seq } => {
                if frames.is_empty() {
                    return vec![];
                }
                let lat: Vec<f64> = frames.iter().map(|f| now - f.t).collect();
                let last_ms = *lat.last().unwrap();
                let mean_ms = lat.iter().sum::<f64>() / lat.len() as f64;
                let max_ms = lat.iter().cloned().fold(f64::MIN, f64::max);
                let last = frames.last().unwrap();
                let note = last.midi.map(|m| format!("midi {m:.2}")).unwrap_or_else(|| "ingen tone".into());
                if !self.quiet {
                    eprintln!(
                        "[{label} {transport}] pakke {:>5} · {} frames · siste {:>6.1} ms · snitt {:>6.1} ms · maks {:>6.1} ms · {note} · rms {:.3}",
                        seq.map(|s| s.to_string()).unwrap_or_else(|| "-".into()),
                        frames.len(),
                        last_ms,
                        mean_ms,
                        max_ms,
                        last.rms
                    );
                }
                let mut stats = self.stats.lock().unwrap();
                let s = stats.entry(label.to_string()).or_default();
                s.packets += 1;
                s.frames += frames.len() as u32;
                s.sum_ms += mean_ms;
                s.max_ms = s.max_ms.max(max_ms);
                if self.quiet && s.last_print.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                    eprintln!(
                        "[{label} {transport}] {} pakker, {} frames, snittforsinkelse {:.1} ms, maks {:.1} ms",
                        s.packets,
                        s.frames,
                        s.sum_ms / s.packets.max(1) as f64,
                        s.max_ms
                    );
                    s.last_print = Some(Instant::now());
                }
                let ack = ServerMsg::Ack { seq, count: frames.len(), last_ms, mean_ms, max_ms, host_time: now };
                vec![serde_json::to_string(&ack).unwrap()]
            }
        }
    }
}

type Shared = Arc<AppState>;

fn no_cache(body: impl IntoResponse, ctype: &'static str) -> Response {
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, ctype.parse().unwrap());
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    (h, body).into_response()
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(st): State<Shared>,
) -> Response {
    ws.on_upgrade(move |socket| ws_session(socket, addr, st))
}

async fn ws_session(socket: WebSocket, addr: SocketAddr, st: Shared) {
    let label = addr.ip().to_string();
    eprintln!("[{label}] WebSocket åpnet");
    let (mut tx, mut rx) = socket.split();
    while let Some(Ok(msg)) = rx.next().await {
        if let Message::Text(text) = msg {
            for reply in st.handle(&label, "wss", text.as_str()) {
                if tx.send(Message::Text(reply.into())).await.is_err() {
                    return;
                }
            }
        }
    }
    eprintln!("[{label}] WebSocket lukket");
}

#[derive(Deserialize)]
struct ClientQuery {
    client: String,
}

/// Transport (b): mobilen åpner denne strømmen, og alle svar kommer her.
async fn sse_handler(
    Query(q): Query<ClientQuery>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(st): State<Shared>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let (tx, rx) = mpsc::unbounded_channel::<String>();
    eprintln!("[{}] SSE-strøm åpnet (klient {})", addr.ip(), clean(&q.client, 40));
    let _ = tx.send(r#"{"type":"sseOpen"}"#.to_string());
    st.sse.lock().unwrap().insert(q.client, tx);
    let stream = UnboundedReceiverStream::new(rx).map(|s| Ok(Event::default().data(s)));
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
}

/// Transport (b): mobilen POSTer meldinger hit. Svar går tilbake over SSE-strømmen.
async fn post_handler(
    Query(q): Query<ClientQuery>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(st): State<Shared>,
    body: String,
) -> StatusCode {
    let label = addr.ip().to_string();
    let replies = st.handle(&label, "post+sse", &body);
    if replies.is_empty() {
        return StatusCode::NO_CONTENT;
    }
    let sender = st.sse.lock().unwrap().get(&q.client).cloned();
    match sender {
        Some(tx) => {
            for r in replies {
                if tx.send(r).is_err() {
                    st.sse.lock().unwrap().remove(&q.client);
                    return StatusCode::CONFLICT;
                }
            }
            StatusCode::NO_CONTENT
        }
        None => {
            eprintln!("[{label}] POST uten åpen SSE-strøm (klient {})", clean(&q.client, 40));
            StatusCode::CONFLICT
        }
    }
}

/// Siden sender feilmeldinger hit, så de havner i terminalen uten utviklerverktøy.
async fn log_handler(ConnectInfo(addr): ConnectInfo<SocketAddr>, body: String) -> StatusCode {
    for line in body.lines().take(50) {
        eprintln!("[{} side] {}", addr.ip(), clean(line, 400));
    }
    StatusCode::NO_CONTENT
}

fn help_page(ip: &str, host: &str, https_port: u16) -> String {
    HELP_HTML
        .replace("{{IP}}", ip)
        .replace("{{HOST}}", host)
        .replace("{{HTTPS_PORT}}", &https_port.to_string())
}

fn app_routes(index_path: &str) -> Router<Shared> {
    Router::new()
        .route(index_path, get(|| async { no_cache(Html(INDEX_HTML), "text/html; charset=utf-8") }))
        .route("/app.js", get(|| async { no_cache(APP_JS, "text/javascript; charset=utf-8") }))
        .route(
            "/pitch-worklet.js",
            get(|| async { no_cache(WORKLET_JS, "text/javascript; charset=utf-8") }),
        )
        .route("/ws", get(ws_handler))
        .route("/api/events", get(sse_handler))
        .route("/api/msg", post(post_handler))
        .route("/api/log", post(log_handler))
}

/// Bare maskinen selv får bruke testsiden over vanlig HTTP (localhost regnes som sikker kontekst,
/// så mikrofonen virker der uten sertifikatvarsel). Alle andre får 403.
async fn loopback_only(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if addr.ip().is_loopback() {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "Lokal test: bare localhost. Bruk https-adressen fra mobil.").into_response()
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    provider
        .install_default()
        .map_err(|_| anyhow::anyhow!("kunne ikke installere rustls-leverandør"))?;

    let ip = match args.ip {
        Some(ip) => ip,
        None => cert::pick_lan_ip().context("fant ingen LAN-IP; bruk --ip")?,
    };
    let ip_s = ip.to_string();
    let host = args.host.clone().unwrap_or_else(|| ip_s.clone());

    let tls = match (&args.cert, &args.key) {
        (Some(c), Some(k)) => {
            eprintln!("Bruker eksternt sertifikat {} (transport c)", c.display());
            axum_server::tls_rustls::RustlsConfig::from_pem_file(c, k).await.context("kunne ikke lese --cert/--key")?
        }
        _ => {
            let dir = args.cert_dir.clone().unwrap_or_else(cert::default_cert_dir);
            let (c, k) = cert::ensure_self_signed(&dir, ip, args.regenerate)?;
            axum_server::tls_rustls::RustlsConfig::from_pem_file(c, k).await?
        }
    };

    let st = Arc::new(AppState {
        start: Instant::now(),
        quiet: args.quiet,
        sse: Mutex::new(HashMap::new()),
        stats: Mutex::new(HashMap::new()),
    });

    let https_addr = SocketAddr::from(([0, 0, 0, 0], args.https_port));
    let http_addr = SocketAddr::from(([0, 0, 0, 0], args.http_port));

    // HTTP-hjelpesiden (port 7080).
    let help_html = Arc::new(help_page(&ip_s, &host, args.https_port));
    let local_test = app_routes("/test").layer(axum::middleware::from_fn(loopback_only)).with_state(st.clone());
    let help = Router::new().merge(local_test).route(
        "/",
        get({
            let h = help_html.clone();
            move || {
                let h = h.clone();
                async move { no_cache(Html((*h).clone()), "text/html; charset=utf-8") }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind(http_addr).await.with_context(|| format!("port {} er opptatt", args.http_port))?;
    tokio::spawn(async move {
        let _ = axum::serve(listener, help.into_make_service_with_connect_info::<SocketAddr>()).await;
    });

    let help_url = format!("http://{host}:{}", args.http_port);
    let test_url = format!("https://{host}:{}", args.https_port);
    eprintln!();
    eprintln!("SalmeStar fase 0 – mobilmikrofon");
    eprintln!("  Hjelpeside (QR peker hit): {help_url}");
    eprintln!("  Testside (HTTPS):          {test_url}");
    eprintln!("  På denne maskinen:         https://localhost:{}", args.https_port);
    eprintln!("  Lokal test uten varsel:    http://localhost:{}/test  (bare fra denne maskinen, ws:// uten TLS)", args.http_port);
    eprintln!();
    eprintln!("{}", cert::qr_text(&help_url));
    eprintln!("Skann QR-koden med mobilen. Ctrl+C avslutter.\n");

    let app = app_routes("/").with_state(st).into_make_service_with_connect_info::<SocketAddr>();
    axum_server::bind_rustls(https_addr, tls).serve(app).await.context("HTTPS-serveren stoppet")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn clean_removes_control_characters() {
        assert_eq!(clean("a\x1b[31mrød\x1b[0m\r\nb\x07", 100), "a?[31mrød?[0m??b?");
        assert!(!clean("\u{9b}31m\x7f", 100).chars().any(|c| c.is_control()));
    }

    #[test]
    fn clean_truncates() {
        assert_eq!(clean("abcdef", 3), "abc");
    }
}
