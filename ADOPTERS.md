# Adopters & Ecosystem Matrix

Track terminals, multiplexers, programs, agents, libraries, and wrappers implementing **OSC 7601** (*Program Lineage Protocol*) and **OSC 7602** (*Authenticated Program Lineage*). Submit a PR to add or update an entry.

## Terminals & Multiplexers

| Terminal / Multiplexer | OSC 7601 (`set` / `spawn` / `clear`) | OSC 7602 (Auth + Lock) | Status | Notes |
|---|---|---|---|---|
| *(Open for early adopters)* | — | — | Seeking feedback | Designed for easy integration alongside OSC 7501 / 7577 (e.g., Ghostty, Rex, WezTerm, Kitty, Contour) |

## Programs & Coding Agents

| Program | OSC 7601 | OSC 7602 | `LINEAGE_*` Env & CLI | `LINEAGE_NOTIFY_DIR` / `edges.jsonl` | Status |
|---|---|---|---|---|---|
| `borg1` | Planned | Planned | Planned | Planned | Primary reference adopter (`borg1-osc` + `borg1-log` v4) |
| Claude Code (via hook adapter) | Planned | — | Planned | Planned | Companion `SessionStart` / `PostToolUse` hook adapter |

## Libraries & Helpers

| Language | Package / Path | OSC 7601 | OSC 7602 | Env / CLI | Dropbox / Ledger |
|---|---|---|---|---|---|
| Rust | [`implementations/rust/`](implementations/rust/) (`osc7601`) | Full | Full | Full | Full |
| POSIX `sh` | [`contrib/lineage-wrap`](contrib/lineage-wrap) | Full | Full | Full | Full |
