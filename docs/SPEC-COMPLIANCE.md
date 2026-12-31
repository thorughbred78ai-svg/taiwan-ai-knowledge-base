# hh-spec compliance

Flagship: bilingual README + ja/ko/fr/de summaries, six-language UI main labels, day/night, mimalloc, socket activation, AI status/start/stop (qwen3.5:0.8b think:false), evidence endpoint, security headers, SKILL/API/MCP/Telegram docs, RustSec, cannot_judge honesty. Long-tail UI strings may remain zh/en.

## hh-spec-v5 personal data protection (hh-pii-v1)
- Adopted 2026-12-31 fleet revamp: `docs/PERSONAL-DATA-PROTECTION.md`, `scripts/check_pii.py`, checker `pii:*` items, verify gate pii-scan step.
- Zero-trust API, rate limit + cumulative anomaly detection, DLP egress scan/redact, data inventory in `docs/PRIVACY.md`; unknown = `cannot_judge`. See PERSONAL-DATA-PROTECTION.md for the full checklist and honest limits.
- VPN/private-network access (hh-vpn-v1): WireGuard mesh/Tailscale, tailnet ACL least privilege, no public exposure, VPN != authorization; see docs/PERSONAL-DATA-PROTECTION.md.
