#!/usr/bin/env python3
"""Stdlib verify gate: spec markers + secret-pattern scan (no values printed)."""
import pathlib, re, sys
root = pathlib.Path(__file__).resolve().parent.parent
required = ["README.md","LICENSE","CHANGELOG.md","src/main.rs","src/kb.rs","docs/API.md"]
missing = [p for p in required if not (root/p).exists()]
pat = re.compile(r"(ghp_[A-Za-z0-9]{20,}|github_pat_|sk-[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}|BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY)")
hits = []
for f in root.rglob("*"):
    if f.is_file() and f.name != "verify_project.py" and "target" not in f.parts and f.suffix in {".rs",".md",".toml",".yml",".json",".html",".py",".sh",".txt"}:
        if pat.search(f.read_text(errors="ignore")):
            hits.append(str(f.relative_to(root)))
print("missing:", missing or "none", "| secret-pattern hits:", hits or "none")
sys.exit(1 if missing or hits else 0)
