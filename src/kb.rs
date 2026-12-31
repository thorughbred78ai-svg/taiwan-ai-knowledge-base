//! Lightweight local RAG core: folder/URL ingestion, chunking,
//! BM25 + TF-IDF hybrid retrieval. No external embedding service,
//! no data leaves the machine except allowlisted URL fetches the
//! operator explicitly requests.
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const MAX_FILES: usize = 500;
pub const MAX_FILE_BYTES: u64 = 2_000_000;
pub const MAX_URL_BYTES: usize = 2_000_000;
pub const CHUNK_CHARS: usize = 800;
pub const CHUNK_OVERLAP: usize = 120;

#[derive(Clone, Serialize)]
pub struct Chunk {
    pub id: usize,
    pub source: String,      // relative path or URL
    pub source_type: String, // "file" | "url"
    pub title: String,
    pub text: String,
    #[serde(skip)]
    pub tokens: HashMap<String, u32>,
    #[serde(skip)]
    pub len: usize,
}

#[derive(Default, Clone, Serialize)]
pub struct IndexStats {
    pub sources: usize,
    pub chunks: usize,
    pub files_skipped: usize,
    pub last_rebuild_unix: u64,
}

#[derive(Default)]
pub struct Index {
    pub chunks: Vec<Chunk>,
    pub stats: IndexStats,
}

/// Tokenize: lowercase ASCII words + CJK bigrams (works for zh/ja/ko
/// without a segmenter dependency).
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut cjk: Vec<char> = Vec::new();
    let flush_word = |w: &mut String, out: &mut Vec<String>| {
        if w.len() >= 2 {
            out.push(std::mem::take(w));
        } else {
            w.clear();
        }
    };
    let flush_cjk = |c: &mut Vec<char>, out: &mut Vec<String>| {
        if c.len() == 1 {
            out.push(c[0].to_string());
        }
        for pair in c.windows(2) {
            out.push(pair.iter().collect());
        }
        c.clear();
    };
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            word.push(ch.to_ascii_lowercase());
        } else if ('\u{4e00}'..='\u{9fff}').contains(&ch)
            || ('\u{3040}'..='\u{30ff}').contains(&ch)
            || ('\u{ac00}'..='\u{d7a3}').contains(&ch)
        {
            flush_word(&mut word, &mut out);
            cjk.push(ch);
        } else {
            flush_word(&mut word, &mut out);
            flush_cjk(&mut cjk, &mut out);
        }
    }
    flush_word(&mut word, &mut out);
    flush_cjk(&mut cjk, &mut out);
    out
}

pub fn chunk_text(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut start = 0usize;
    loop {
        let end = (start + CHUNK_CHARS).min(chars.len());
        let piece: String = chars[start..end].iter().collect();
        let piece = piece.trim().to_string();
        if !piece.is_empty() {
            chunks.push(piece);
        }
        if end >= chars.len() {
            break;
        }
        start = end.saturating_sub(CHUNK_OVERLAP);
    }
    chunks
}

fn make_chunks(
    start_id: usize,
    source: &str,
    source_type: &str,
    title: &str,
    text: &str,
) -> Vec<Chunk> {
    chunk_text(text)
        .into_iter()
        .enumerate()
        .map(|(i, piece)| {
            let toks = tokenize(&piece);
            let mut tokens: HashMap<String, u32> = HashMap::new();
            for t in &toks {
                *tokens.entry(t.clone()).or_default() += 1;
            }
            Chunk {
                id: start_id + i,
                source: source.to_string(),
                source_type: source_type.to_string(),
                title: title.to_string(),
                len: toks.len().max(1),
                text: piece,
                tokens,
            }
        })
        .collect()
}

const TEXT_EXTS: [&str; 8] = ["md", "txt", "json", "csv", "html", "htm", "log", "rst"];

pub fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let lower = html.to_lowercase();
    let mut skip_until: Option<&str> = None;
    let bytes: Vec<char> = html.chars().collect();
    let lower_chars: Vec<char> = lower.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(end_tag) = skip_until {
            if lower_chars[i..].starts_with(&end_tag.chars().collect::<Vec<_>>()[..]) {
                skip_until = None;
                in_tag = true;
            }
            i += 1;
            continue;
        }
        match bytes[i] {
            '<' => {
                let rest: String = lower_chars[i..(i + 8).min(lower_chars.len())]
                    .iter()
                    .collect();
                if rest.starts_with("<script") {
                    skip_until = Some("</script>");
                } else if rest.starts_with("<style") {
                    skip_until = Some("</style>");
                }
                in_tag = true;
            }
            '>' => {
                in_tag = false;
                out.push('\n');
            }
            c if !in_tag => out.push(c),
            _ => {}
        }
        i += 1;
    }
    out.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Scan a folder recursively. Symlinks are not followed, hidden and
/// build directories are skipped, every file must stay under root.
pub fn scan_folder(root: &Path) -> Result<Index, String> {
    let root_canon = root
        .canonicalize()
        .map_err(|e| format!("knowledge folder not readable: {e}"))?;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root_canon.clone()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let ft = match entry.file_type() {
                Ok(f) => f,
                Err(_) => continue,
            };
            if ft.is_symlink() || name.starts_with('.') {
                continue;
            }
            if ft.is_dir() {
                if !matches!(name.as_str(), "target" | "node_modules" | "__pycache__") {
                    stack.push(path);
                }
            } else if ft.is_file() {
                let ext = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if TEXT_EXTS.contains(&ext.as_str()) {
                    files.push(path);
                }
            }
        }
    }
    files.sort();
    let mut index = Index::default();
    let mut skipped = 0usize;
    for path in files.into_iter().take(MAX_FILES) {
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        if meta.len() > MAX_FILE_BYTES || !path.starts_with(&root_canon) {
            skipped += 1;
            continue;
        }
        let raw = match std::fs::read_to_string(&path) {
            Ok(r) => r,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let text = if ext == "html" || ext == "htm" {
            strip_html(&raw)
        } else {
            raw
        };
        let rel = path
            .strip_prefix(&root_canon)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| rel.clone());
        let start = index.chunks.len();
        index
            .chunks
            .extend(make_chunks(start, &rel, "file", &title, &text));
        index.stats.sources += 1;
    }
    index.stats.chunks = index.chunks.len();
    index.stats.files_skipped = skipped;
    index.stats.last_rebuild_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Ok(index)
}

pub fn add_url_document(index: &mut Index, url: &str, title: &str, text: &str) -> usize {
    index
        .chunks
        .retain(|c| !(c.source_type == "url" && c.source == url));
    let start = index.chunks.len();
    let new = make_chunks(start, url, "url", title, text);
    let n = new.len();
    index.chunks.extend(new);
    for (i, c) in index.chunks.iter_mut().enumerate() {
        c.id = i;
    }
    index.stats.chunks = index.chunks.len();
    n
}

/// Validate a URL against the operator allowlist. HTTPS only, no IP
/// literals, no localhost/.local, host must equal or be a subdomain
/// of an allowlisted domain. This is the SSRF boundary.
pub fn validate_url(url: &str, allowlist: &[String]) -> Result<String, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or("only https:// URLs are allowed")?;
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    if hostport.contains('@') {
        return Err("URL credentials are not allowed".into());
    }
    let host = hostport.split(':').next().unwrap_or("").to_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.parse::<std::net::IpAddr>().is_ok()
        || !host.contains('.')
    {
        return Err("host is not allowed".into());
    }
    let allowed = allowlist.iter().any(|d| {
        let d = d.trim().to_lowercase();
        host == d || host.ends_with(&format!(".{d}"))
    });
    if !allowed {
        return Err(format!(
            "host {host} is not in KB_URL_ALLOWLIST; cannot_judge"
        ));
    }
    Ok(host)
}

#[derive(Serialize)]
pub struct Hit {
    pub chunk_id: usize,
    pub source: String,
    pub source_type: String,
    pub title: String,
    pub score: f64,
    pub snippet: String,
}

/// Hybrid BM25 + TF-IDF cosine retrieval.
pub fn search(index: &Index, query: &str, top_k: usize) -> Vec<Hit> {
    let q_tokens = tokenize(query);
    if q_tokens.is_empty() || index.chunks.is_empty() {
        return Vec::new();
    }
    let n = index.chunks.len() as f64;
    let avg_len = index.chunks.iter().map(|c| c.len).sum::<usize>() as f64 / n;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for c in &index.chunks {
        for t in c.tokens.keys() {
            *df.entry(t.as_str()).or_default() += 1;
        }
    }
    let idf = |t: &str| -> f64 {
        let d = *df.get(t).unwrap_or(&0) as f64;
        ((n - d + 0.5) / (d + 0.5) + 1.0).ln().max(0.0)
    };
    let mut q_tf: HashMap<&str, u32> = HashMap::new();
    for t in &q_tokens {
        *q_tf.entry(t.as_str()).or_default() += 1;
    }
    let q_norm: f64 = q_tf
        .iter()
        .map(|(t, c)| (*c as f64 * idf(t)).powi(2))
        .sum::<f64>()
        .sqrt()
        .max(1e-9);

    let mut scored: Vec<(f64, &Chunk)> = Vec::new();
    for c in &index.chunks {
        let mut bm25 = 0.0f64;
        let mut dot = 0.0f64;
        let mut c_norm_sq = 0.0f64;
        for (t, cnt) in &c.tokens {
            let w = *cnt as f64 * idf(t);
            c_norm_sq += w * w;
        }
        for (t, qc) in &q_tf {
            if let Some(cnt) = c.tokens.get(*t) {
                let tf = *cnt as f64;
                bm25 += idf(t) * (tf * 2.2)
                    / (tf + 1.2 * (0.25 + 0.75 * c.len as f64 / avg_len.max(1.0)));
                dot += (*qc as f64 * idf(t)) * (tf * idf(t));
            }
        }
        let cosine = dot / (q_norm * c_norm_sq.sqrt().max(1e-9));
        let score = bm25 + 4.0 * cosine;
        if score > 0.0 {
            scored.push((score, c));
        }
    }
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
        .into_iter()
        .take(top_k.clamp(1, 20))
        .map(|(score, c)| Hit {
            chunk_id: c.id,
            source: c.source.clone(),
            source_type: c.source_type.clone(),
            title: c.title.clone(),
            score: (score * 1000.0).round() / 1000.0,
            snippet: c.text.chars().take(600).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_bigrams() {
        let t = tokenize("淹水預警 flood");
        assert!(t.contains(&"淹水".to_string()));
        assert!(t.contains(&"flood".to_string()));
    }

    #[test]
    fn chunk_overlap() {
        let text = "a".repeat(2000);
        assert!(chunk_text(&text).len() >= 3);
    }

    #[test]
    fn url_allowlist_blocks_ssrf() {
        let allow = vec!["gov.tw".to_string()];
        assert!(validate_url("https://www.gov.tw/x", &allow).is_ok());
        assert!(validate_url("http://www.gov.tw/x", &allow).is_err());
        assert!(validate_url("https://127.0.0.1/x", &allow).is_err());
        assert!(validate_url("https://localhost/x", &allow).is_err());
        assert!(validate_url("https://evilgov.tw/x", &allow).is_err());
        assert!(validate_url("https://user@www.gov.tw/x", &allow).is_err());
    }

    #[test]
    fn bm25_ranks_relevant_first() {
        let mut idx = Index::default();
        idx.chunks = make_chunks(0, "a.md", "file", "a", "淹水預警 雨量 河川水位 淹水");
        let start = idx.chunks.len();
        idx.chunks
            .extend(make_chunks(start, "b.md", "file", "b", "捷運 公車 交通 班次"));
        let hits = search(&idx, "淹水預警", 5);
        assert_eq!(hits[0].source, "a.md");
    }

    #[test]
    fn strip_html_removes_script() {
        let out = strip_html("<p>hello</p><script>alert(1)</script>");
        assert!(out.contains("hello") && !out.contains("alert"));
    }
}
