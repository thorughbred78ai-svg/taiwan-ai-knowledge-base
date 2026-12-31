# Architecture

```
folder (KB_ROOT) ─┐
                  ├─ chunk (800/120) ─ BM25+TF-IDF index (in memory)
allowlisted URL ──┘                          │
question ─ retrieve top-k ─ Ollama qwen3.5:0.8b think:false ─ cited answer
```

Single Rust binary (axum + mimalloc), socket activation, 600s idle exit.
GeoSecure/sibling projects discover via `GET /api/geo/catalog` and query
`/api/search` or `/api/ask` (see docs/GEO-INTEGRATION.md).
