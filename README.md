# Program Lineage Protocol (`OSC 7601` / `OSC 7602`)

> **Status:** Draft Specification (`rev 0.2`, 2026-12-27) · MIT Licensed

A lightweight, program-agnostic specification for recording and sharing **session lineage** (forks, rewinds, spawned children, spinoffs, and handoffs) across **terminals**, **child processes**, and **parent session logs** — even across different programs, tabs, worktrees, and machines.

Designed as an open companion to the terminal-native design philosophy of **OSC 7501** (*Program Status Protocol*) and **OSC 7577** (*Program Resume Protocol*): colon-separated `key=value` escape sequences, Standard Base64 UTF-8 paths, zero screen-scraping, and POSIX-shell-friendly tooling.

## The Problem

When interactive tools and coding agents fork a session, rewind a conversation, spin off a fresh worktree in another terminal tab, or spawn a nested child run, provenance is dropped at the boundary:

1. **Forked sessions** often do not persist where they were forked from.
2. **Spawned or spun-off sessions** rarely know which parent session launched them — especially across different tools (e.g., Claude Code spawning `borg1` or Codex, or vice versa) or across separate terminal tabs.
3. **Terminals and session managers** have no live signal that Pane A is opening or forking Pane B, forcing brittle process-tree, transcript-graph, or screen-scraping heuristics.
4. **Parent session logs** cannot safely be written to by child processes because live parents hold file locks and own monotonic sequence numbers.

## Four Cooperating Surfaces, One Data Model

Everything in this repository shares a single cross-agent **Session Reference** (`app`, `id`, plus optional `host`, `machine`, `cwd`, `log`, `at`) and extensible relationship vocabulary (`fork`, `rewind`, `spawn`, `spinoff`, `handoff`):

| Layer | Mechanism | Purpose |
|---|---|---|
| **Terminal (Core)** | **`OSC 7601`** ([`SPEC.md`](SPEC.md)) | Unauthenticated, SSH/hook-friendly escape sequence (`op=set`, `op=spawn`, `op=clear`) so terminals build live cross-pane lineage graphs |
| **Terminal (Auth Add-on)** | **`OSC 7602`** ([`SPEC-7602.md`](SPEC-7602.md)) | Optional per-pane `OSC7602_TOKEN` + SHA-256 `mac` locking a pane's lineage record against spoofed subprocess stdout |
| **Parent → Child Handoff** | **`PROGRAM_LINEAGE_*` env + CLI flags** ([`SPEC.md`](SPEC.md#10-process-handoff-environment-variables--cli-flags)) | Discrete POSIX-friendly env vars (`PROGRAM_LINEAGE_APP`/`PROGRAM_LINEAGE_ID` ambient self, `PROGRAM_LINEAGE_ANCESTORS` chain, `PROGRAM_LINEAGE_PARENT_*` explicit override, scrub-all) and recommended CLI flags (`--parent`, `--parent-rel`, `--no-parent`, `--session-id`) |
| **Parent Log & Cross-Agent Ledger** | **`PROGRAM_LINEAGE_NOTIFY_DIR` + XDG `edges.jsonl`** ([`SPEC.md`](SPEC.md#11-parent-log-back-channel--fallback-ledger)) | Atomic `0700` file dropbox for live parents + `$XDG_STATE_HOME/program-lineage/edges.jsonl` (`0600`) fallback ledger, reusing one canonical JSON edge schema |

Each layer works alone: a script can read the environment variables and ignore everything else. See [adopting part of the protocol](SPEC.md#11-adopting-part-of-this-protocol).

## Quick Examples

### 1. Terminal wire format (`OSC 7601`)

Declare this pane's session and its parent (after a cross-agent spinoff):

```text
ESC ] 7601 ; op=set:app=borg1:id=019a0000-0000-7000-8000-000000000002:host=devbox-1:cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBpLXd0LWF1dGg=:parent_app=claude-code:parent_id=parent-001:rel=spinoff:parent_at=msg_42 ESC \
```

Announce an outgoing child spawn from a parent pane (works even if the child does not emit `OSC 7601` yet):

```text
ESC ] 7601 ; op=spawn:app=borg1:id=019a0000-0000-7000-8000-000000000002:child_app=codex:child_id=019a0000-0000-7000-8000-000000000003:rel=spawn:at=43 ESC \
```

Clear the live pane binding on exit (without erasing recorded graph edges):

```text
ESC ] 7601 ; op=clear ESC \
```

### 2. Process handoff (`PROGRAM_LINEAGE_*` env & CLI)

```sh
# Running parent exports its own identity to tools/hooks:
export PROGRAM_LINEAGE_APP=claude-code
export PROGRAM_LINEAGE_ID=parent-001
export PROGRAM_LINEAGE_HOST=devbox-1
export PROGRAM_LINEAGE_CWD=/home/alice/projects/api
export PROGRAM_LINEAGE_LOG=/home/alice/.claude/projects/api/parent-001.jsonl

# A direct subprocess child inherits PROGRAM_LINEAGE_* as its parent (rel=spawn),
# or a cross-tab launcher passes explicit CLI flags:
borg1 --parent claude-code:parent-001 --parent-rel spinoff --parent-at msg_42 \
      --parent-cwd /home/alice/projects/api --session-id 019a0000-0000-7000-8000-000000000002
```

A script can read the whole chain without opening any files. Here Claude Code `c1` started Codex `x1`, which started Claude Code `c2`, which ran the script. Codex does not need to follow the spec:

```sh
PROGRAM_LINEAGE_ANCESTORS=claude-code:c1,codex:x1
PROGRAM_LINEAGE_APP=claude-code
PROGRAM_LINEAGE_ID=c2
```

[SPEC.md section 10.5](SPEC.md#105-finding-the-current-session) covers the remaining case, where the innermost agent does not follow the spec.

### 3. Canonical Lineage Edge JSON (`PROGRAM_LINEAGE_NOTIFY_DIR` & `edges.jsonl`)

```json
{
  "v": 1,
  "ts_ms": 1795820001000,
  "rel": "spinoff",
  "parent": {
    "app": "claude-code",
    "id": "parent-001",
    "at": "msg_42",
    "host": "devbox-1",
    "cwd": "/home/alice/projects/api",
    "log": "/home/alice/.claude/projects/api/parent-001.jsonl"
  },
  "child": {
    "app": "borg1",
    "id": "019a0000-0000-7000-8000-000000000002",
    "host": "devbox-1",
    "cwd": "/home/alice/projects/api-wt-auth",
    "log": "/home/alice/.borg1/sessions/019a0000-0000-7000-8000-000000000002.jsonl"
  }
}
```

## Repository Contents

| Path | Description |
|---|---|
| [`SPEC.md`](SPEC.md) | Authoritative **OSC 7601 Program Lineage Protocol** specification (`rev 0.2`), covering wire syntax, env/CLI handoff, parent dropbox, XDG ledger, and JSON log conventions |
| [`SPEC-7602.md`](SPEC-7602.md) | Companion **OSC 7602 Authenticated Program Lineage** specification (`rev 0.2`) with SHA-256 MAC and pane lock-on-verify |
| [`docs/PRIOR-ART.md`](docs/PRIOR-ART.md) | Survey and comparison against OSC 7501, OSC 7577, OSC 7, OSC 3008, OSC 26, W3C Trace Context, OpenTelemetry GenAI, OpenLineage, and ACP |
| [`schemas/`](schemas/) | JSON Schema (Draft 2020-12) definitions for `SessionRef`, `LineageEdge`, `ChildLinked`, and `ChildHeader` |
| [`test-vectors/`](test-vectors/) | Machine-readable valid and invalid test vectors for OSC 7601, OSC 7602 SHA-256 MACs, pane-lock transitions, env precedence/scrubbing, and canonical edge JSON |
| [`contrib/lineage-wrap`](contrib/lineage-wrap) | Zero-dependency POSIX `sh` helper for emitting OSC 7601/7602, resolving/scrubbing `PROGRAM_LINEAGE_*`, and writing atomic dropbox/ledger edges |
| [`implementations/rust/`](implementations/rust/) | Pure-Rust `osc7601` reference crate implementing every layer and verifying every test vector in CI |
| [`ADOPTERS.md`](ADOPTERS.md) | Ecosystem tracker for terminals, programs/agents, libraries, and hook adapters |

## Running Verification Locally

```sh
# Rust reference crate (includes all test-vectors/*.json checks)
cargo test --manifest-path implementations/rust/Cargo.toml

# POSIX shell helper test suite
sh contrib/test-lineage-wrap.sh
```

## Contributing & Collaboration

This specification is intentionally published as `rev 0.2` draft for open collaboration with terminal emulators, multiplexers, coding agents, and CLI tool authors. Feedback on wire edge cases, OSC number coordination, additional language libraries, and new test vectors is very welcome via issues and pull requests.

## License

[MIT](LICENSE)
