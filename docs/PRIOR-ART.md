# Prior Art & Design Rationale

This document surveys the terminal OSC protocols, distributed tracing standards, and coding-agent session models that informed **OSC 7601** (*Program Lineage Protocol*) and **OSC 7602** (*Authenticated Program Lineage*).

---

## 1. Terminal OSC Protocols

| Protocol | Author / Origin | Scope | What `OSC 7601` / `7602` Adopted or Avoided |
|---|---|---|---|
| **OSC 7501** (*Program Status Protocol*, rev 0.4) | Mitchell Hashimoto / Superlogical / Ghostty | Live operational state (`idle`, `working`, `blocked`, `done`, `error`, `clear`) | **Adopted:** Colon `key=value` syntax, `[A-Za-z0-9_.+-]{1,32}` `app` grammar, Standard Base64 UTF-8 text fields, C0/DEL/C1 control-char ban, `4096 B` cap, full-replacement semantics, unknown keys ignored, blind-emit safety, optional `?` + `DA1` feature query, and program-agnostic framing (facts only; terminal owns UI). |
| **OSC 7577** (*Program Resume Protocol*, rev 0.5) | Superlogical / Rex | Authenticated relaunch hints (`argv`, `cwd`) across terminal restarts | **Adopted in `OSC 7602`:** Per-pane `OSC7602_TOKEN` env feature detection + pre-thread scrubbing, plain `sha256(body + ":" + token)` MAC (POSIX-shell friendly, length-extension safe), `±60s` + monotonic timestamp replay window, and ignored-vs-rejected failure semantics. Kept separate from `OSC 7601` so core lineage works over SSH, containers, and thin hooks. |
| **OSC 7** (*Working Directory*, RFC 8089) | XTerm / VTE / iTerm2 / Ghostty / WezTerm | Shell CWD (`file://<host><pct-path>`) | **Informed locators:** Confirmed the need to pair machine (`host`) with paths across SSH. Unlike OSC 7, `OSC 7601` keeps `host`, `machine`, `cwd`, and `log` as independent optional fields so remote/privacy-redacted/SQLite sessions can carry `host`/`machine` even when `cwd` or `log` is omitted. |
| **OSC 3008** (*UAPI.15 Hierarchical Context Signalling*) | systemd v258 / UAPI Group | Nested single-PTY execution stack (`shell -> ssh -> container -> command`) | **Adopted:** Distinguishing human-readable `host` from stable `machine` (`machineid`). **Diverged:** OSC 3008 models a single-PTY execution stack with semicolon `\x3b` escaping; it does not represent durable cross-tab/cross-agent conversation graphs (forks, rewinds, spinoffs, handoffs). |
| **OSC 26** (*Terminal Agent Protocol*) | Otty | AI-agent-specific status, prompts, and sidebar UI metadata | **Avoided:** Coupling the wire protocol to AI-agent-specific UI chrome makes adoption harder for general-purpose terminals like Ghostty, Kitty, and WezTerm. Keeping `OSC 7601` program-agnostic follows OSC 7501/7577. |

### Occupied OSC Namespace Reference

ECMA-48 has no formal OSC registry. Known public allocations consulted to avoid collisions:

- `0`, `2`: Window / icon title
- `4`, `5`, `10–19`, `104`, `105`, `110–119`: Dynamic colors
- `7`: Working directory (`file://`)
- `8`: Hyperlinks
- `9`, `9;4`: Notifications / ConEmu progress
- `21`, `22`: Kitty color / mouse cursor shape
- `26`: Otty Terminal Agent Protocol
- `52`: Clipboard
- `99`: Kitty notifications
- `133`: FinalTerm semantic shell integration
- `633`: VS Code shell integration
- `777`: urxvt / VTE notifications
- `1337`: iTerm2 extensions
- `3008`: systemd hierarchical context signalling
- `5113`: Kitty file transfer (`FILE` on T9 keypad)
- `7501`: Program Status Protocol (Superlogical / Ghostty)
- `7577`: Program Resume Protocol (Superlogical / Rex)
- `9001`: ConEmu / experimental terminal extensions

**Why `7601` and `7602`:** Sits in an unclaimed neutral block adjacent to the `75xx` neighborhood without risking collisions with unpublished internal Superlogical `75xx` drafts.

---

## 2. Distributed Tracing & Lineage Standards

| Standard | Key Idea | How `OSC 7601` Applies It |
|---|---|---|
| **W3C Trace Context** (`TRACEPARENT` / `TRACESTATE` + OTel CLI / `otel-cli`) | Process-boundary propagation via inherit-as-parent, overwrite-with-self; OTel distinguishes **parent-child** spans from **Span Links** for async/forked edges | Directly inspired `PROGRAM_LINEAGE_*` ambient self vars + `PROGRAM_LINEAGE_PARENT_*` explicit overrides + scrub-all, as well as distinguishing `spawn` from `fork`/`rewind`/`spinoff`/`handoff`. Chose discrete `PROGRAM_LINEAGE_*` vars over a single encoded string so plain POSIX shell scripts and hooks need zero parser. The optional `PROGRAM_LINEAGE_ANCESTORS` is the one exception: a chain has no fixed length, so it is a comma-separated list. |
| **OpenTelemetry GenAI Semantic Conventions** | `gen_ai.conversation.id` + `gen_ai.agent.id` + `session.id`, plus JSON-RPC `params._meta` propagation | Confirms that a session record should name its program as well as its ID (`app` and `id`). Sessions are compared by `id` alone (`SPEC.md` §10.5). |
| **OpenLineage** (`ParentRunFacet`) | Append-only events declaring `{ parent: { run, job } }` rather than mutating old parent records in place | Informed the canonical nested `SessionRef` + append-only `LineageEdge` (`edges.jsonl` / `PROGRAM_LINEAGE_NOTIFY_DIR` / parent `child_linked` record). |
| **Agent Client Protocol (ACP)** | Defines `session/fork` JSON-RPC method while leaving lineage in unstandardized `_meta` | `SessionRef` and `LineageEdge` map cleanly into ACP `_meta` without protocol breakage. |
| **`AI_AGENT`** ([agents.md proposal](https://github.com/agentsmd/agents.md/issues/136), open) | One variable naming the agent a command runs under; the outermost agent wins | Complementary. It answers "which agent", not "which session", so it is never used as a session ID. |

---

## 3. Coding-Agent Ecosystem Findings

Across real coding-agent CLIs (Claude Code, Codex, OpenCode, Muse, Pi, `borg1`, DeepSeek Harness, Goose, Cursor, GitHub Copilot, Grok Build, Kimi Code, Qwen Code, Hermes Agent, Kiro, Amp, Factory Droid) and cross-worktree orchestrators (`agent-fork`, session mappers):

1. **Fragmented self-ID env vars:** Every agent invented a different variable (`CLAUDE_CODE_SESSION_ID`, `CODEX_THREAD_ID`, `OPENCODE_SESSION_ID`, `MUSE_SESSION_ID`, `PI_SESSION_ID`, `BORG1_SESSION_ID`, `DSH_SESSION_ID`, `AGENT_SESSION_ID`, and others in `SPEC.md` Section 10.7) and none exports a shared cross-agent contract. When agents nest, a script inherits several of them and cannot tell which is innermost, so `rev 0.2` makes sessions remove the others' variables before starting anything.
2. **Missing persisted parent lineage:** Agents that omit `parent_session_id` force external tools into brittle heuristics (over 1,000 lines of transcript graph inference and out-of-band claim files).
3. **Heterogeneous checkpoint IDs:** Some logs use monotonic integer `seq` (`borg1`), while others use entry UUIDs (Claude Code, Pi). Making `at` an opaque ASCII token supports all of them.
4. **Live-parent `flock` contention:** When a running agent invokes a fork or spawns a child inside a `Bash` tool call, the parent holds an exclusive lock on its own JSONL log. Using `PROGRAM_LINEAGE_NOTIFY_DIR` (atomic file dropbox drained by the parent under its own lock) solves parent-log recording cleanly without sockets, IPC daemons, or lock races.
5. **Generic variable names collide:** `rev 0.1` used `LINEAGE_*`, but LineageOS exports `LINEAGE_BUILD`, which the cleanup rule deleted. `rev 0.2` uses `PROGRAM_LINEAGE_*`.
