# Taiwan AI Knowledge Base / 台灣 AI 知識庫

![Demo](docs/demo.gif)

## Docker (one command)

```bash
docker run --rm -p 127.0.0.1:8940:8940 ghcr.io/thorughbred78ai-svg/taiwan-ai-knowledge-base:latest
# then open http://127.0.0.1:8940/
```

Or build locally: `docker compose up --build`. The container binds
`0.0.0.0:8940` internally; the example publishes on loopback only.
This service has no login by default — do not expose it to the public
internet without a reverse proxy / access control. Docker 一鍵啟動如上；
預設僅綁本機，對外暴露前請加存取控制。


<!-- hh-flagship-demo-v1 -->
> **Static hosted demo:** [https://thorughbred78ai-svg.github.io/flagship-demo.html#taiwan-ai-knowledge-base](https://thorughbred78ai-svg.github.io/flagship-demo.html#taiwan-ai-knowledge-base) — screenshot + synthetic sample output, no backend/live data. **Local trial:** `KB_ROOT=./knowledge cargo run --release` → http://127.0.0.1:8940

**Taiwan AI Knowledge Base** is a local-first Rust MIT RAG service: index your folders and allowlisted URLs, retrieve with BM25 + TF-IDF, and get cited answers from a local Ollama model — unknown questions return `cannot_judge`.

[繁體中文](README.md) | [English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Français](README.fr.md) | [Deutsch](README.de.md)

![Screenshot](docs/screenshot.png)

## Use cases / When to use

- Ask cited questions over your own documents without cloud upload.
- Build a small local knowledge base for a team, office or research topic.
- Index allowlisted public URLs alongside local files with SSRF guards.

Not for: Not a neural-embedding or PDF pipeline; answers are only as good as indexed sources and unknown questions return cannot_judge.

## Architecture

![Taiwan AI Knowledge Base architecture: a chosen folder and allowlisted https URLs are indexed locally, retrieved with BM25 plus TF-IDF hybrid search, and answered by a local Ollama model with citations; unknown questions return cannot_judge.](docs/architecture.png)

<details>
<summary>Architecture diagram source (Mermaid)</summary>

```mermaid
flowchart LR
  DOCS[Folder KB_ROOT + allowlisted URLs] --> INDEX[Indexer: chunks]
  INDEX --> RETRIEVE[BM25 + TF-IDF retrieval]
  RETRIEVE --> AI[Local Ollama with citations]
  AI --> API[Browser / API]
```

</details>


Local-first RAG knowledge base (Rust flagship): index a chosen folder
and allowlisted URLs, retrieve with BM25 + TF-IDF hybrid search, and
answer with a local Ollama model (`qwen3.5:0.8b`, `think:false`)
with citations. No cloud path; confidential material never leaves
the machine. Unknown = `cannot_judge`, never fabricated, never "safe".

本機優先 RAG 知識庫（Rust 旗艦規格）：索引指定資料夾與白名單網址，
BM25 + TF-IDF 混合檢索，本機 Ollama 回答並附引用。無雲端路徑，
機密不離開本機；查無來源回 `cannot_judge`，不捏造、不代表安全。

## Run / 執行

```sh
KB_ROOT=./knowledge cargo run --release   # http://127.0.0.1:8940
```

Environment: `KB_ROOT` (folder to index), `KB_URL_ALLOWLIST`
(comma-separated domains, default `gov.tw`), `OLLAMA_URL`
(default `http://127.0.0.1:11434`), `KB_MODEL`
(default `qwen3.5:0.8b`), `BIND_ADDR` / `PORT` (default 8940).

## API

- `POST /api/ask {q}` — cited local-AI answer
- `POST /api/search {q, top_k}` — retrieved chunks only
- `POST /api/index/rebuild` — re-index `KB_ROOT`
- `POST /api/index/url {url}` — index an allowlisted https URL
- `GET /api/status`, `/api/health`, `/api/ai/status`,
  `/api/evidence`, `/api/geo/catalog`, `/api/security`

## Security / 資安

Binds 127.0.0.1; CSP/nosniff/frame-DENY/no-referrer/no-store;
URL sources are https + allowlist only, no redirects, no
IP/localhost (SSRF guard); symlinks not followed; file/size caps;
no personal data collection. External deployment requires auth +
TLS + operator authorization. AI output needs expert final judgment
(Taiwan Executive Yuan generative-AI guidelines).

## Demo

See `docs/DEMO.md`. Hosted demo is not verified; run locally.
Screenshot: `docs/screenshot.png` (real local capture).

Creator: HHHuang. License: MIT OR Apache-2.0.
