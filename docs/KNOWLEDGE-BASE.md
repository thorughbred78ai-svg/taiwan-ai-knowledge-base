# Knowledge base guide / 知識庫指南

## Folder source
Set `KB_ROOT` to the folder to index (md/txt/json/csv/html, recursive,
symlinks not followed, 500 files / 2MB each cap). Rebuild via UI or
`POST /api/index/rebuild`. Restart re-indexes automatically.

## URL source
`KB_URL_ALLOWLIST=gov.tw,example.org` then add https URLs in the UI.
Redirects are not followed (SSRF guard): submit the final URL.
Fetched text is indexed in memory; restart clears URL documents.

## Ask
Retrieval first (BM25+TF-IDF), then local Ollama answers only from
retrieved chunks with [n] citations. No source = cannot_judge.
