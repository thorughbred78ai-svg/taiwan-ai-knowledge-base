//! Taiwan AI Knowledge Base — lightweight local RAG flagship.
//! Folder + allowlisted-URL ingestion, BM25/TF-IDF retrieval,
//! local Ollama (qwen3.5:0.8b, think:false) answers with citations.
//! Security first: binds 127.0.0.1, no personal data collection,
//! confidential material never escalates to cloud (no cloud at all),
//! unknown answers are cannot_judge, never fabricated.
mod kb;

use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_PORT: u16 = 8940;

struct App {
    index: RwLock<kb::Index>,
    kb_root: PathBuf,
    allowlist: Vec<String>,
    ollama_url: String,
    model: String,
    ai_enabled: AtomicBool,
    last_activity: AtomicU64,
}

type Shared = Arc<App>;

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| default.to_string())
}

async fn security_headers(req: axum::extract::Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'",
        ),
    );
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

async fn touch(State(app): State<Shared>, req: axum::extract::Request, next: Next) -> Response {
    app.last_activity.store(now_unix(), Ordering::Relaxed);
    next.run(req).await
}

fn cannot_judge(reason: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({
            "status": "cannot_judge",
            "reason": reason,
            "note": "cannot_judge does not mean the answer is safe or does not exist; verify with the original source / expert judgment."
        })),
    )
}

async fn health(State(app): State<Shared>) -> Json<Value> {
    let idx = app.index.read().unwrap();
    Json(json!({
        "status": "ok", "service": "taiwan-ai-knowledge-base", "version": VERSION,
        "chunks": idx.stats.chunks, "sources": idx.stats.sources,
        "model": app.model, "think": false
    }))
}

async fn status(State(app): State<Shared>) -> Json<Value> {
    let idx = app.index.read().unwrap();
    let mut sources: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for c in &idx.chunks {
        if seen.insert(c.source.clone()) {
            sources.push(json!({"source": c.source, "type": c.source_type, "title": c.title}));
        }
    }
    Json(json!({
        "service": "taiwan-ai-knowledge-base", "version": VERSION,
        "kb_root": app.kb_root.to_string_lossy(),
        "url_allowlist": app.allowlist,
        "ollama_url": app.ollama_url, "model": app.model, "think": false,
        "ai_enabled": app.ai_enabled.load(Ordering::Relaxed),
        "stats": idx.stats, "sources": sources,
        "retrieval": "BM25 + TF-IDF cosine hybrid (local, no embedding service)",
        "limits": {"max_files": kb::MAX_FILES, "max_file_bytes": kb::MAX_FILE_BYTES,
                   "chunk_chars": kb::CHUNK_CHARS}
    }))
}

async fn rebuild(State(app): State<Shared>) -> impl IntoResponse {
    let root = app.kb_root.clone();
    match tokio::task::spawn_blocking(move || kb::scan_folder(&root)).await {
        Ok(Ok(mut fresh)) => {
            // keep URL documents across folder rebuilds
            let mut idx = app.index.write().unwrap();
            let url_chunks: Vec<kb::Chunk> = idx
                .chunks
                .iter()
                .filter(|c| c.source_type == "url")
                .cloned()
                .collect();
            fresh.chunks.extend(url_chunks);
            for (i, c) in fresh.chunks.iter_mut().enumerate() {
                c.id = i;
            }
            fresh.stats.chunks = fresh.chunks.len();
            let stats = fresh.stats.clone();
            *idx = fresh;
            Json(json!({"status": "ok", "stats": stats})).into_response()
        }
        Ok(Err(e)) => cannot_judge(&e).into_response(),
        Err(e) => cannot_judge(&format!("rebuild task failed: {e}")).into_response(),
    }
}

#[derive(Deserialize)]
struct UrlReq {
    url: String,
}

async fn add_url(State(app): State<Shared>, Json(req): Json<UrlReq>) -> impl IntoResponse {
    if req.url.len() > 2000 {
        return cannot_judge("url too long").into_response();
    }
    if let Err(e) = kb::validate_url(&req.url, &app.allowlist) {
        return cannot_judge(&e).into_response();
    }
    let url = req.url.clone();
    let fetched = tokio::task::spawn_blocking(move || fetch_url(&url)).await;
    match fetched {
        Ok(Ok((title, text))) => {
            let mut idx = app.index.write().unwrap();
            let n = kb::add_url_document(&mut idx, &req.url, &title, &text);
            Json(json!({"status": "ok", "url": req.url, "chunks_added": n,
                        "total_chunks": idx.stats.chunks}))
            .into_response()
        }
        Ok(Err(e)) => cannot_judge(&e).into_response(),
        Err(e) => cannot_judge(&format!("fetch task failed: {e}")).into_response(),
    }
}

/// Fetch with curl: https only, no redirects (a redirect target must
/// be re-submitted and re-validated against the allowlist), hard
/// timeout and size cap.
fn fetch_url(url: &str) -> Result<(String, String), String> {
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "--proto",
            "=https",
            "--max-time",
            "15",
            "--max-filesize",
            "2000000",
            "-A",
            "taiwan-ai-knowledge-base/0.1 (local RAG indexer)",
            "-w",
            "\n__HTTP_STATUS__:%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| format!("curl unavailable: {e}"))?;
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    let (content, code) = match body.rsplit_once("\n__HTTP_STATUS__:") {
        Some((c, s)) => (c.to_string(), s.trim().to_string()),
        None => (body, String::new()),
    };
    if code.starts_with('3') {
        return Err(format!(
            "upstream returned redirect {code}; submit the final allowlisted URL directly (redirects are not followed, SSRF guard); cannot_judge"
        ));
    }
    if code != "200" {
        return Err(format!("upstream HTTP {code}; cannot_judge"));
    }
    if content.len() > kb::MAX_URL_BYTES {
        return Err("document too large; cannot_judge".into());
    }
    let title = extract_title(&content).unwrap_or_else(|| url.to_string());
    let text = if content.contains('<') {
        kb::strip_html(&content)
    } else {
        content
    };
    if text.trim().is_empty() {
        return Err("no extractable text; cannot_judge".into());
    }
    Ok((title, text))
}

fn extract_title(html: &str) -> Option<String> {
    let lower = html.to_lowercase();
    let start = lower.find("<title>")? + 7;
    let end = lower[start..].find("</title>")? + start;
    let t = html[start..end].trim().to_string();
    if t.is_empty() {
        None
    } else {
        Some(t.chars().take(200).collect())
    }
}

#[derive(Deserialize)]
struct QueryReq {
    q: String,
    top_k: Option<usize>,
}

async fn search(State(app): State<Shared>, Json(req): Json<QueryReq>) -> impl IntoResponse {
    if req.q.trim().is_empty() || req.q.len() > 500 {
        return cannot_judge("empty or oversized query").into_response();
    }
    let idx = app.index.read().unwrap();
    let hits = kb::search(&idx, &req.q, req.top_k.unwrap_or(5));
    if hits.is_empty() {
        return cannot_judge("no matching chunks in the knowledge base").into_response();
    }
    Json(json!({"status": "ok", "query": req.q, "hits": hits})).into_response()
}

async fn ask(State(app): State<Shared>, Json(req): Json<QueryReq>) -> impl IntoResponse {
    if req.q.trim().is_empty() || req.q.len() > 500 {
        return cannot_judge("empty or oversized question").into_response();
    }
    let hits = {
        let idx = app.index.read().unwrap();
        kb::search(&idx, &req.q, req.top_k.unwrap_or(5))
    };
    if hits.is_empty() {
        return cannot_judge(
            "no relevant source found; refusing to fabricate an answer",
        )
        .into_response();
    }
    let citations: Vec<Value> = hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            json!({"n": i + 1, "source": h.source, "type": h.source_type,
                   "title": h.title, "score": h.score, "snippet": h.snippet})
        })
        .collect();
    if !app.ai_enabled.load(Ordering::Relaxed) {
        return Json(json!({
            "status": "cannot_judge", "reason": "AI gate is stopped; showing retrieved sources only",
            "citations": citations
        }))
        .into_response();
    }
    let context = hits
        .iter()
        .enumerate()
        .map(|(i, h)| format!("[{}] ({}) {}", i + 1, h.source, h.snippet))
        .collect::<Vec<_>>()
        .join("\n\n");
    let prompt = format!(
        "You are a local knowledge-base assistant. Answer ONLY from the sources below. \
         Cite sources as [1], [2]. If the sources do not contain the answer, reply exactly: cannot_judge. \
         Answer in the language of the question. Be concise.\n\nSources:\n{context}\n\nQuestion: {}",
        req.q
    );
    let ollama = app.ollama_url.clone();
    let model = app.model.clone();
    let answer =
        tokio::task::spawn_blocking(move || ollama_generate(&ollama, &model, &prompt)).await;
    match answer {
        Ok(Ok(text)) => Json(json!({
            "status": "ok", "question": req.q, "answer": text.trim(),
            "model": app.model, "think": false, "citations": citations,
            "note": "AI answer from local sources; expert final judgment required."
        }))
        .into_response(),
        Ok(Err(e)) => Json(json!({
            "status": "cannot_judge",
            "reason": format!("local model unavailable ({e}); showing retrieved sources only"),
            "citations": citations
        }))
        .into_response(),
        Err(e) => cannot_judge(&format!("ask task failed: {e}")).into_response(),
    }
}

fn ollama_generate(base: &str, model: &str, prompt: &str) -> Result<String, String> {
    let payload = json!({
        "model": model, "prompt": prompt, "stream": false, "think": false,
        "options": {"temperature": 0.2, "num_predict": 400}
    })
    .to_string();
    let out = std::process::Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "45",
            "-H",
            "Content-Type: application/json",
            "-d",
            &payload,
            &format!("{base}/api/generate"),
        ])
        .output()
        .map_err(|e| format!("curl unavailable: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ollama curl exit {}",
            out.status.code().unwrap_or(-1)
        ));
    }
    let v: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("bad ollama JSON: {e}"))?;
    v.get("response")
        .and_then(|r| r.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "ollama response missing".to_string())
}

async fn ai_status(State(app): State<Shared>) -> Json<Value> {
    Json(json!({
        "ai_enabled": app.ai_enabled.load(Ordering::Relaxed),
        "default_local_model": app.model, "think": false,
        "concurrency": 1, "timeout_s": 45,
        "cloud_escalation": "never for confidential/personal/sensitive/unknown; this service has no cloud path",
        "note": "start/stop toggles this service's AI gate only, not the shared Ollama daemon"
    }))
}

async fn ai_start(State(app): State<Shared>) -> Json<Value> {
    app.ai_enabled.store(true, Ordering::Relaxed);
    Json(json!({"status": "ok", "ai_enabled": true}))
}

async fn ai_stop(State(app): State<Shared>) -> Json<Value> {
    app.ai_enabled.store(false, Ordering::Relaxed);
    Json(json!({"status": "ok", "ai_enabled": false}))
}

async fn evidence(State(app): State<Shared>) -> Json<Value> {
    let idx = app.index.read().unwrap();
    Json(json!({
        "evidence": "registry",
        "sources": idx.stats.sources, "chunks": idx.stats.chunks,
        "note": "answers cite indexed chunks; missing evidence is cannot_judge, never safe/zero"
    }))
}

/// GeoSecure / sibling-project integration descriptor: other local
/// projects (via GeoSecure catalogue/federation) discover this
/// knowledge base and query /api/search or /api/ask.
async fn geo_catalog(State(app): State<Shared>) -> Json<Value> {
    let idx = app.index.read().unwrap();
    Json(json!({
        "id": "taiwan-ai-knowledge-base", "version": VERSION,
        "module": "foundation", "port": DEFAULT_PORT,
        "chunks": idx.stats.chunks, "sources": idx.stats.sources,
        "endpoints": {
            "search": "POST /api/search {q, top_k}",
            "ask": "POST /api/ask {q}",
            "rebuild": "POST /api/index/rebuild",
            "add_url": "POST /api/index/url {url} (allowlist only)"
        },
        "conformance_claimed": false,
        "note": "register in GeoSecure GeoCatalog/federation to let sibling projects query this knowledge base"
    }))
}

async fn security() -> Json<Value> {
    Json(json!({
        "bind": "127.0.0.1 by default; external deployment requires auth + TLS + operator authorization",
        "personal_data": "none collected; do not paste secrets/personal data into questions or indexed folders",
        "url_sources": "https + operator allowlist only, no redirects, no IP/localhost (SSRF guard)",
        "cloud": "no cloud path; confidential material never leaves this machine",
        "headers": "CSP, nosniff, frame DENY, no-referrer, permissions-policy, no-store"
    }))
}

#[tokio::main]
async fn main() {
    let kb_root = PathBuf::from(env_or("KB_ROOT", "knowledge"));
    let allowlist: Vec<String> = env_or("KB_URL_ALLOWLIST", "gov.tw")
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let initial = kb::scan_folder(&kb_root).unwrap_or_default();
    eprintln!(
        "taiwan-ai-knowledge-base v{VERSION}: {} chunks from {} sources ({})",
        initial.stats.chunks,
        initial.stats.sources,
        kb_root.display()
    );
    let socket_activated = std::env::var("LISTEN_FDS")
        .map(|v| v.trim() != "0")
        .unwrap_or(false);
    let app: Shared = Arc::new(App {
        index: RwLock::new(initial),
        kb_root,
        allowlist,
        ollama_url: env_or("OLLAMA_URL", "http://127.0.0.1:11434"),
        model: env_or("KB_MODEL", "qwen3.5:0.8b"),
        ai_enabled: AtomicBool::new(true),
        last_activity: AtomicU64::new(now_unix()),
    });

    if socket_activated {
        let watcher = app.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                if now_unix() - watcher.last_activity.load(Ordering::Relaxed) > 600 {
                    eprintln!("idle 600s, exiting (socket activation)");
                    std::process::exit(0);
                }
            }
        });
    }

    let router = Router::new()
        .route("/", get(|| async { Html(include_str!("index.html")) }))
        .route("/api/health", get(health))
        .route("/api/status", get(status))
        .route("/api/index/rebuild", post(rebuild))
        .route("/api/index/url", post(add_url))
        .route("/api/search", post(search))
        .route("/api/ask", post(ask))
        .route("/api/ai/status", get(ai_status))
        .route("/api/ai/start", post(ai_start))
        .route("/api/ai/stop", post(ai_stop))
        .route("/api/evidence", get(evidence))
        .route("/api/geo/catalog", get(geo_catalog))
        .route("/api/security", get(security))
        .layer(middleware::from_fn_with_state(app.clone(), touch))
        .layer(middleware::from_fn(security_headers))
        .with_state(app);

    let listener = if socket_activated {
        use std::os::unix::io::FromRawFd;
        let std_listener = unsafe { std::net::TcpListener::from_raw_fd(3) };
        std_listener.set_nonblocking(true).ok();
        match tokio::net::TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("socket activation listener failed: {e}");
                std::process::exit(1);
            }
        }
    } else {
        let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| {
            let port = std::env::var("PORT")
                .ok()
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(DEFAULT_PORT);
            format!("127.0.0.1:{port}")
        });
        match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => {
                eprintln!("listening on http://{addr}");
                l
            }
            Err(e) => {
                eprintln!("bind {addr} failed: {e}");
                std::process::exit(1);
            }
        }
    };
    if let Err(e) = axum::serve(listener, router).await {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}
