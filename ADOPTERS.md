# Adopters & Ecosystem Matrix

Track terminals, multiplexers, programs, agents, libraries, and wrappers implementing **OSC 7601** (*Program Lineage Protocol*) and **OSC 7602** (*Authenticated Program Lineage*). Submit a PR to add or update an entry.

## Terminals & Multiplexers

| Terminal / Multiplexer | OSC 7601 (`set` / `spawn` / `clear`) | OSC 7602 (Auth + Lock) | Status | Notes |
|---|---|---|---|---|
| *(Open for early adopters)* | — | — | Seeking feedback | Designed for easy integration alongside OSC 7501 / 7577 (e.g., Ghostty, Rex, WezTerm, Kitty, Contour) |

## Programs & Coding Agents

| Program | OSC 7601 | OSC 7602 | `PROGRAM_LINEAGE_*` Env & CLI | `PROGRAM_LINEAGE_NOTIFY_DIR` / `edges.jsonl` | Status |
|---|---|---|---|---|---|
| `borg1` | In progress | In progress | In progress | In progress | Primary reference adopter (`rev 0.1` implemented on feature branch; needs the `rev 0.2` variable names and cleanup rule before release) |
| Claude Code (via hook adapter) | Planned | — | Planned | Planned | Planned companion `SessionStart` / `PostToolUse` hook adapter (using [`contrib/lineage-wrap`](contrib/lineage-wrap)) |

## Libraries & Helpers

| Language | Package / Path | OSC 7601 | OSC 7602 | Env / CLI | Dropbox / Ledger |
|---|---|---|---|---|---|
| Rust | [`implementations/rust/`](implementations/rust/) (`osc7601`) | Full | Full | Full | Full |
| POSIX `sh` | [`contrib/lineage-wrap`](contrib/lineage-wrap) | Full | Full | Full | Full |

## Rollout & Adapter Roadmap

1. **Specification & Reference Tooling (Published, `rev 0.2`):** Wire specs ([`SPEC.md`](SPEC.md), [`SPEC-7602.md`](SPEC-7602.md)), Draft 2020-12 JSON schemas, valid/invalid test vectors, pure-Rust `osc7601` crate, and zero-dependency POSIX `contrib/lineage-wrap`.
2. **Native Coding-Agent Adoption (In Progress):** End-to-end reference implementation in `borg1` covering OSC 7601/7602 emission, `PROGRAM_LINEAGE_*` scrubbing/export, `--parent*` / `--no-parent` CLI flags, private `0700` `PROGRAM_LINEAGE_NOTIFY_DIR` dropbox draining, and session log persistence.
3. **Hook Adapters & Cross-Tab Launchers (Planned):** Turnkey `SessionStart` / `PostToolUse` hook adapters for agents without native support (such as Claude Code) and launcher conventions for passing `--parent` / `PROGRAM_LINEAGE_NOTIFY_DIR` across terminal tabs and worktrees.
