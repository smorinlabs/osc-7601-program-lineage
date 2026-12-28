# Program Lineage Protocol (`OSC 7601`)

**Revision:** `0.2` (Draft)  
**Date:** `2026-12-27`  
**Status:** Open Draft Proposal  
**Companion Specification:** [`SPEC-7602.md`](SPEC-7602.md) (*Authenticated Program Lineage — `OSC 7602`*)

---

## 1. Overview

The **Program Lineage Protocol** defines a minimal, program-agnostic way for interactive terminal programs, coding agents, shells, editors, and workflow tools to **declare their session identity**, **propagate parent provenance across process and terminal-tab boundaries**, and **record bidirectional parent↔child relationships** across:

1. **Terminals and multiplexers** — via the **`OSC 7601`** escape sequence over the PTY.
2. **Child processes and launchers** — via the **`PROGRAM_LINEAGE_*`** environment variable contract and recommended CLI flags.
3. **Parent and child session logs** — via an atomic parent dropbox (**`PROGRAM_LINEAGE_NOTIFY_DIR`**), a user-local fallback ledger (**`$XDG_STATE_HOME/program-lineage/edges.jsonl`**), and canonical JSON schemas.

Like **OSC 7501** (*Program Status Protocol*), `OSC 7601` communicates **facts only** and leaves presentation (tab trees, badges, jump-to-parent shortcuts, session maps) entirely to the terminal or downstream tooling.

### 1.1 Adopting Part of This Protocol

Each part works alone. A program **MAY** implement any row below without the others:

| Goal | Implement |
|---|---|
| Let the programs you start know which session started them | Sections 10.1, 10.4 and 10.6 |
| Find out which session started you (scripts, build tools) | Section 10.5 |
| Keep a durable record of parent links | Section 11 |
| Show lineage live in a terminal | Sections 4–8 |

There is one dependency: a session that exports the variables of Section 10.1 **MUST** also follow the cleanup rule of Section 10.4, because readers rely on it.

---

## 2. Motivation

Modern terminal workflows routinely branch and fan out:

- A user **forks** a long-running coding-agent conversation into a second git worktree to explore an alternative design.
- A session **rewinds** to an earlier checkpoint to retry a branch without losing the original history.
- A parent session **spawns** nested child runs (`exec`, subagents, build workers) or **spins off** a fresh side task in a new terminal tab — frequently across *different* programs (for example, Claude Code spawning `borg1` or Codex, or vice versa).
- A task is **handed off** to a fresh session on another machine or container.

Today, provenance is lost at every boundary:

- Most agents do not persist where a fork came from, forcing external orchestrators to maintain custom claim files and heuristic transcript-graph inference engines.
- Newly spawned or spun-off sessions have no standard way to learn which parent session created them, what program the parent ran, or where the parent's workspace and log live.
- Terminal emulators and multiplexers have no live protocol signal that Pane A is opening or forking Pane B.
- Child processes cannot safely append to a live parent's session log because the parent owns the file lock and monotonic sequence counter (or uses an incompatible storage format).

`OSC 7601` and its companion process/log conventions solve all four problems with one small shared data model.

---

## 3. Conventions

The key words **MUST**, **MUST NOT**, **REQUIRED**, **SHALL**, **SHALL NOT**, **SHOULD**, **SHOULD NOT**, **RECOMMENDED**, **MAY**, and **OPTIONAL** in this document are to be interpreted as described in RFC 2119 and RFC 8174.

- `ESC` denotes byte `0x1B`.
- `OSC` denotes `ESC ]` (`0x1B 0x5D`).
- `ST` (String Terminator) denotes `ESC \` (`0x1B 0x5C`) or `BEL` (`0x07`). Emitters **SHOULD** emit `ESC \`. Terminals **MUST** accept both `ESC \` and `BEL`.
- **Forbidden control characters** are C0 (`U+0000..=U+001F`), DEL (`U+007F`), and C1 (`U+0080..=U+009F`).
- **Standard Base64** means RFC 4648 Section 4 (`+`, `/`, `=` padding) with no embedded whitespace or line breaks.

### Shared Data Model

Every layer in this specification uses the same **Session Reference** and **Relationship** types:

| Field | Required | Grammar / Format | Meaning |
|---|---|---|---|
| `app` | Yes | `[A-Za-z0-9_.+-]{1,32}` | Stable program identifier (same grammar as OSC 7501 `app`, e.g. `borg1`, `claude-code`, `codex`, `nvim`). Programs listed in Section 10.7 use the name given there |
| `id` | Yes | `[A-Za-z0-9_.+-]{1,128}` | Program-native session identifier (e.g. UUIDv7, UUIDv4, ULID, `ses_...`). It **SHOULD** be unique across programs, because sessions are compared by `id` alone (Section 10.5) |
| `rel` | On edges | `[a-z][a-z0-9_-]{0,31}` | Relationship from parent to child (standard values below; unknown valid tokens **MUST** be preserved) |
| `at` | Optional | `[A-Za-z0-9_.+-]{1,128}` | Opaque checkpoint, sequence number, or message/turn ID in the parent where the branch or spawn occurred (e.g. `42`, `msg_019a`) |
| `host` | Optional | `[A-Za-z0-9._-]{1,253}` | Human-readable machine hostname (DNS or local hostname, e.g. `devbox-1`) |
| `machine` | Optional | `[A-Za-z0-9_.+-]{1,128}` | Stable collision-free machine identifier (e.g. hex `/etc/machine-id` or hashed platform UUID, without colons) |
| `cwd` | Optional | UTF-8 string, `1..=1024` bytes, no forbidden controls | Working directory / worktree where the session operates |
| `log` | Optional | UTF-8 string, `1..=1024` bytes, no forbidden controls | Durable session log or transcript location (file path or URI); omitted for ephemeral or non-file stores |

#### Standard `rel` Values

| `rel` | Meaning |
|---|---|
| `fork` | Child starts from a copied/branched prefix of the parent's history |
| `rewind` | Child branches from an earlier checkpoint (`at`) of the parent's history |
| `spawn` | Direct child, subagent, or nested invocation launched by the parent |
| `spinoff` | Fresh independent side session launched from the parent in a separate context, tab, or worktree with a brief |
| `handoff` | Fresh continuation session carrying forward the parent's goal (same or different program/machine) |

Implementations **MUST** accept and preserve any other syntactically valid `[a-z][a-z0-9_-]{0,31}` `rel` token for forward compatibility.

---

## 4. Syntax

An `OSC 7601` sequence has one of two forms:

```text
ESC ] 7601 ; key=value[:key=value...] ST
ESC ] 7601 ; ? ST
```

### Parsing Rules

1. The payload after `7601;` is either the literal single byte `?` (feature query) or one or more `key=value` pairs separated by `:` (`0x3A`).
2. Each pair is split on the **first** `=` (`0x3D`). This allows Standard Base64 `=` padding characters inside encoded values.
3. Keys **MUST** match `[a-z_]{1,32}`. Empty pairs, pairs without `=`, or empty values are malformed.
4. **Duplicate keys:** If any key appears more than once in the same sequence, the entire sequence **MUST** be discarded.
5. **Unknown keys:** Any syntactically valid key not defined by this specification **MUST** be ignored rather than causing rejection, provided its value contains no forbidden control characters and the whole sequence obeys size limits.
6. **Whole-sequence rejection:** If any required key is missing, any known key fails validation, any Base64 value fails decoding or contains invalid UTF-8 or forbidden control characters, or the total sequence exceeds `MAX_SEQUENCE_BYTES` (`4096`), the terminal **MUST** discard the entire sequence without modifying existing state.
7. **Reserved keys for `OSC 7602`:** The keys `pid`, `time`, and `mac` are reserved for the companion authenticated protocol ([`SPEC-7602.md`](SPEC-7602.md)). Unauthenticated `OSC 7601` parsers **MUST** ignore them as non-core keys and **MUST NOT** treat their presence in `OSC 7601` as authentication.

---

## 5. Keys

### Operation Selector

| Key | Format | Required | Notes |
|---|---|---|---|
| `op` | `set` \| `spawn` \| `clear` | **Yes** | Selects the operation. Unknown `op` values cause the sequence to be ignored. |

### `op=set` (Pane Session & Parent Declaration)

Declares the emitting pane's active session and, optionally, its immediate parent. Replaces the pane's active session record completely.

| Key | Format | Required | Notes |
|---|---|---|---|
| `app` | `[A-Za-z0-9_.+-]{1,32}` | **Yes** | Active session's program ID |
| `id` | `[A-Za-z0-9_.+-]{1,128}` | **Yes** | Active session's ID |
| `host` | `[A-Za-z0-9._-]{1,253}` | No | Active session's hostname |
| `machine` | `[A-Za-z0-9_.+-]{1,128}` | No | Active session's stable machine ID |
| `cwd` | Standard Base64 UTF-8 (`1..=1024` decoded B) | No | Active session's working directory |
| `log` | Standard Base64 UTF-8 (`1..=1024` decoded B) | No | Active session's log/transcript path or URI |
| `parent_app` | `[A-Za-z0-9_.+-]{1,32}` | Conditional* | Parent's program ID |
| `parent_id` | `[A-Za-z0-9_.+-]{1,128}` | Conditional* | Parent's session ID |
| `rel` | `[a-z][a-z0-9_-]{0,31}` | Conditional* | Relationship from parent to this session |
| `parent_at` | `[A-Za-z0-9_.+-]{1,128}` | No* | Branch/spawn checkpoint in parent |
| `parent_host` | `[A-Za-z0-9._-]{1,253}` | No* | Parent's hostname |
| `parent_machine` | `[A-Za-z0-9_.+-]{1,128}` | No* | Parent's stable machine ID |
| `parent_cwd` | Standard Base64 UTF-8 (`1..=1024` decoded B) | No* | Parent's working directory |
| `parent_log` | Standard Base64 UTF-8 (`1..=1024` decoded B) | No* | Parent's log/transcript path or URI |

**\*Parent completeness rule:** If **any** of `parent_app`, `parent_id`, `rel`, `parent_at`, `parent_host`, `parent_machine`, `parent_cwd`, or `parent_log` is present in `op=set`, then **`parent_app`, `parent_id`, and `rel` MUST all be present**. Otherwise the sequence is invalid and **MUST** be discarded.

### `op=spawn` (Outgoing Child Announcement)

Emitted by a parent pane when it forks, rewinds, spawns, spins off, or hands off to another session. This allows terminals to observe the parent→child edge immediately — even when the child program does not yet emit `OSC 7601` or runs in another tab.

| Key | Format | Required | Notes |
|---|---|---|---|
| `app` | `[A-Za-z0-9_.+-]{1,32}` | **Yes** | Emitting parent's program ID |
| `id` | `[A-Za-z0-9_.+-]{1,128}` | **Yes** | Emitting parent's session ID |
| `child_app` | `[A-Za-z0-9_.+-]{1,32}` | **Yes** | Spawned child's program ID |
| `rel` | `[a-z][a-z0-9_-]{0,31}` | **Yes** | Relationship from parent to child |
| `child_id` | `[A-Za-z0-9_.+-]{1,128}` | No | Spawned child's session ID (**SHOULD** be sent whenever known; MAY be omitted if unknown at launch time) |
| `at` | `[A-Za-z0-9_.+-]{1,128}` | No | Checkpoint/sequence in parent at which child was created |
| `child_host` | `[A-Za-z0-9._-]{1,253}` | No | Child's target hostname |
| `child_machine` | `[A-Za-z0-9_.+-]{1,128}` | No | Child's target machine ID |
| `child_cwd` | Standard Base64 UTF-8 (`1..=1024` decoded B) | No | Child's target working directory |
| `child_log` | Standard Base64 UTF-8 (`1..=1024` decoded B) | No | Child's target log path or URI |

`op=spawn` does **not** replace the pane's active `op=set` record; it appends an outgoing lineage edge event anchored at `(app, id)`.

### `op=clear` (Clear Active Pane Binding)

Clears the emitting pane's active session record. No additional keys are required (optional `app` and `id` MAY be included for diagnostics and MUST be valid if present).

`op=clear` **MUST NOT** delete historical lineage edges already recorded in the terminal's session graph.

---

## 6. Feature Detection

Feature detection is **optional** and follows OSC 7501:

- **Blind emission is explicitly allowed.** Conforming terminals silently ignore unrecognized OSC sequences.
- **Query / reply:** A program MAY send `ESC ] 7601 ; ? ESC \` followed immediately by Primary Device Attributes (`CSI c` / `DA1`) during startup. A supporting terminal responds with `ESC ] 7601 ; ? ESC \` before its `DA1` reply, enabling zero-timeout detection without startup delay.
- **Authenticated upgrade (`OSC 7602`):** Terminals that also implement `OSC 7602` advertise support via the `OSC7602_TOKEN` environment variable (see [`SPEC-7602.md`](SPEC-7602.md)).

---

## 7. Record Lifetime & Terminal State

1. **Full replacement on `op=set`:** Every `op=set` replaces the pane's active session record completely. When a program switches sessions (for example `/new`, `/resume`, `/fork`, `/rewind`), it **MUST** emit a complete new `op=set` repeating all applicable fields.
2. **Active binding cleanup:** Terminals **SHOULD** clear a pane's active session binding on:
   - explicit `op=clear`,
   - process exit (PTY EOF / foreground job exit),
   - shell prompt marker (`OSC 133;A`), or
   - full terminal reset (`RIS`, `ESC c`).
3. **Preserved transitions:** Soft reset (`DECSTR`) and alternate-screen transitions **MUST NOT** clear the active session record.
4. **Graph retention:** Terminals **MAY** retain observed `(parent -> child, rel)` edges from `op=set` and `op=spawn` in a bounded in-memory or persisted workspace graph even after a pane clears or closes.
5. **Deduplication:** Multiple `op=set` and `op=spawn` reports describing the same `parent.id -> child.id` edge **SHOULD** be merged idempotently (enriching missing optional locators rather than creating duplicate graph edges).

---

## 8. Guidance for Programs

1. **Emit `op=set` on startup and every session transition** (`/new`, `/resume`, `/fork`, `/rewind`).
2. **Emit `op=spawn` when launching or forking another session** — including when a built-in command or tool creates a sibling/child session in another tab or subprocess.
3. **Emit `op=clear` on intentional exit** (when stdout/stderr is a TTY). On abrupt signals (`SIGHUP`, `SIGTERM`), exiting without `op=clear` is acceptable; terminals clear live bindings on process exit.
4. **Never leak secrets into locators:** Never place API keys, session tokens, or prompt contents in `id`, `cwd`, or `log`.
5. **Preserve headroom for `OSC 7602`:** Keep `op=set` and `op=spawn` bodies under `3968` bytes where feasible so the identical body fits under `4096` bytes when wrapped with `OSC 7602`'s `pid`, `time`, and `mac`.
6. **Automatic upgrade to `OSC 7602`:** If a native interactive program observes `OSC7602_TOKEN` at startup, it **SHOULD** take and scrub `OSC7602_TOKEN` before spawning threads or subprocesses and emit `OSC 7602` instead of `OSC 7601` (falling back to `OSC 7601` automatically when `OSC7602_TOKEN` is absent, such as over SSH or inside containers).

---

## 9. Threat Model & Security

`OSC 7601` is intentionally **unauthenticated** (matching OSC 7501 and OSC 7) so it works seamlessly over SSH, inside containers, through multiplexers, and from lightweight shell/agent hooks.

### Threats

- **Untrusted stdout injection (`cat evil.log`, `git diff`, remote output):** Malicious text written to a pane's PTY can emit forged `OSC 7601` sequences.
- **Cross-pane spoofing:** A compromised pane could try to claim another pane's session identity or inject edges between unrelated panes.
- **Path traversal / unsafe file opening:** A forged `cwd` or `log` path could point at sensitive files (e.g. `/etc/passwd`, `/dev/...`, remote UNC paths).
- **Resource exhaustion:** Unbounded payloads or flood sequences could exhaust terminal memory.

### Mandatory Mitigations

1. **Strictly non-executable:** Terminals **MUST NEVER** execute commands, scripts, or binaries derived from `OSC 7601` fields. (Session resumption belongs exclusively to authenticated `OSC 7577`.)
2. **Pane scoping:** An `OSC 7601` sequence arriving on Pane X **MUST ONLY** update Pane X's active record or attach an outgoing `op=spawn` edge attributed to Pane X. It **MUST NEVER** overwrite Pane Y's active session record.
3. **Explicit user action on locators:** Terminals **MUST** treat `cwd` and `log` as untrusted hints; opening a `log` file or navigating to a `cwd` **MUST** require explicit user action (and **SHOULD** verify `host`/`machine` matches the local machine before accessing local files).
4. **Strict validation and bounded state:** Reject any sequence violating character grammars, containing forbidden control characters, duplicating keys, or exceeding `4096` bytes. Bound stored historical graph edges (e.g. LRU cap per workspace).
5. **Local spoof protection via `OSC 7602`:** Terminals wanting cryptographic protection against untrusted subprocess stdout inside local panes **SHOULD** implement companion [`OSC 7602`](SPEC-7602.md), which locks a pane to its owning `pid` once a valid authenticated report arrives.

---

## 10. Process Handoff: Environment Variables & CLI Flags

Terminals alone cannot pass parent provenance into a newly spawned child process. Programs adopting this specification **SHOULD** implement the following single-format, POSIX-shell-friendly handoff contract.

### 10.1 Ambient Self Environment Variables

Every running session **SHOULD** export its *own* identity into child subprocesses (shell tools, hooks, plugins, scripts) so that:
- any nested child session automatically discovers its parent, and
- launchers/hooks (`session-spinoff`, `agent-fork`, wrappers) can discover the current session without vendor-specific variables.

| Variable | Required | Value |
|---|---|---|
| `PROGRAM_LINEAGE_APP` | Yes | Current session's `app` |
| `PROGRAM_LINEAGE_ID` | Yes | Current session's `id` |
| `PROGRAM_LINEAGE_HOST` | Optional | Current session's `host` |
| `PROGRAM_LINEAGE_MACHINE` | Optional | Current session's `machine` |
| `PROGRAM_LINEAGE_CWD` | Optional | Current session's `cwd` (raw UTF-8 path, *not* Base64) |
| `PROGRAM_LINEAGE_LOG` | Optional | Current session's `log` (raw UTF-8 path/URI, *not* Base64) |
| `PROGRAM_LINEAGE_AT` | Optional | Current checkpoint/sequence/turn in parent |
| `PROGRAM_LINEAGE_NOTIFY_DIR` | Optional | Live parent's private `0700` dropbox directory (Section 11) |
| `PROGRAM_LINEAGE_ANCESTORS` | Optional | The sessions above the current session, outermost first (Section 10.6) |

A session that also exports a variable listed in Section 10.7 **MUST** give it the same value as `PROGRAM_LINEAGE_ID`. A subagent with its own session ID is an ordinary child session. A subagent that shares its parent's ID is the same session.

### 10.2 Explicit Launch-Time Parent Environment Variables

When a launcher opens a child in a **new terminal tab/PTY**, or starts a program that follows this specification but does not yet accept `--parent` CLI flags, it sets explicit launch-time parent variables:

| Variable | Required | Value |
|---|---|---|
| `PROGRAM_LINEAGE_PARENT_APP` | Yes* | Parent's `app` |
| `PROGRAM_LINEAGE_PARENT_ID` | Yes* | Parent's `id` |
| `PROGRAM_LINEAGE_PARENT_REL` | Optional | Relationship `rel` (defaults to `spawn` if omitted) |
| `PROGRAM_LINEAGE_PARENT_AT` | Optional | Parent checkpoint `at` |
| `PROGRAM_LINEAGE_PARENT_HOST` | Optional | Parent's `host` |
| `PROGRAM_LINEAGE_PARENT_MACHINE` | Optional | Parent's `machine` |
| `PROGRAM_LINEAGE_PARENT_CWD` | Optional | Parent's `cwd` |
| `PROGRAM_LINEAGE_PARENT_LOG` | Optional | Parent's `log` |
| `PROGRAM_LINEAGE_PARENT` | Opt-out only | Literal `none` suppresses all ambient env parent inheritance |

*\*When `PROGRAM_LINEAGE_PARENT_APP` or `PROGRAM_LINEAGE_PARENT_ID` is set, both **MUST** be present and valid for an explicit parent env override to take effect.*

A launcher **MUST NOT** set these variables for a program that is not known to follow this specification. Such a program passes them on unchanged, so the next session to start inside it would record the launcher as its parent and skip the program in between. The launcher records the edge itself instead (Section 11, Layer 2).

### 10.3 Recommended CLI Flags

Native programs **SHOULD** support the following CLI flags:

| Flag | Meaning |
|---|---|
| `--parent <app>:<id>` | Explicit parent session (or bare `<id>`, defaulting `app` to self) |
| `--parent-rel <rel>` | Relationship (`fork`, `rewind`, `spawn`, `spinoff`, `handoff`; defaults to `spawn`, or `fork` when paired with `--fork`) |
| `--parent-at <token>` | Opaque parent checkpoint/sequence token |
| `--parent-host <host>` | Parent hostname |
| `--parent-machine <id>` | Parent stable machine ID |
| `--parent-cwd <path>` | Parent working directory |
| `--parent-log <path>` | Parent log path or URI |
| `--no-parent` | Explicitly start a root session with no parent (ignores `PROGRAM_LINEAGE_*` env) |
| `--session-id <id>` | Pin the child's session ID upfront (enables launchers to know `child_id` before launch) |

### 10.4 Precedence & Scrub-All Invariant (CRITICAL)

At session startup, resolve parent provenance in strict descending precedence:

1. **Opt-out:** `--no-parent` (or `PROGRAM_LINEAGE_PARENT=none` when no `--parent` flag is passed) → **no parent**.
2. **CLI flags:** `--parent` (+ `--parent-*`).
3. **Explicit parent env:** `PROGRAM_LINEAGE_PARENT_APP` + `PROGRAM_LINEAGE_PARENT_ID` (+ `PROGRAM_LINEAGE_PARENT_*`).
4. **Current session:** the session found by Section 10.5, with default `rel = "spawn"`. If Section 10.5 finds several sessions in an unknown order, no parent is recorded.
5. **None:** Root session.

Inherited values that do not match the grammar in Section 3 **MUST** be treated as unset. A session **MUST NOT** record itself as its own parent, for example when it is resumed from inside itself. An explicit parent that names the session itself is ignored, as if it had not been given. If the declared session (Section 10.5) is the session itself and there is no undeclared session, no parent is recorded. An entry of an inherited `PROGRAM_LINEAGE_ANCESTORS` never becomes the parent.

**Scrub-all invariant:** Before spawning *any* subprocess (shell tool, hook, plugin, child process), a program **that has its own session** **MUST**, after resolving its parent and ancestors:

1. remove **all** inherited `PROGRAM_LINEAGE_*` variables (including `PROGRAM_LINEAGE_PARENT*`, `PROGRAM_LINEAGE_NOTIFY_DIR`, and `PROGRAM_LINEAGE_ANCESTORS`),
2. remove every variable listed in Section 10.7, except one that holds this session's own `id`, and
3. inject only its *own* fresh ambient `PROGRAM_LINEAGE_*` variables (plus its own `PROGRAM_LINEAGE_NOTIFY_DIR`, if used).

This guarantees:
- one-shot `PROGRAM_LINEAGE_PARENT_*` values never leak to grandchildren,
- stale grandparent fields (e.g. `PROGRAM_LINEAGE_LOG` from a grandparent when the child is ephemeral) never leak,
- an inherited `PROGRAM_LINEAGE_NOTIFY_DIR` never belongs to a session further out than the declared session (Section 10.5), and
- a Section 10.7 variable that is still set was set by a session further in, which is what makes Section 10.5 reliable.

Only names that start with `PROGRAM_LINEAGE_` belong to this specification. Other `LINEAGE_*` variables **MUST** be left alone: LineageOS, for example, exports `LINEAGE_BUILD`.

**Programs without a session of their own** (scripts, build tools, shells, most launchers) **MUST NOT** apply this rule. They **SHOULD** pass `PROGRAM_LINEAGE_*` and the Section 10.7 variables through unchanged. Otherwise the lineage ends at the first build script.

### 10.5 Finding the Current Session

A script or tool with no session of its own uses these steps to find the session that started it. A new session uses the same steps to find its parent (Section 10.4, step 4).

1. Read `PROGRAM_LINEAGE_APP` and `PROGRAM_LINEAGE_ID`. If both are valid, they name the **declared** session.
2. Read each variable listed in Section 10.7. Ignore values that are empty, invalid, or equal to the declared session's `id`. A new session that is looking for its parent also ignores values equal to its own `id`. Those that remain name **undeclared** sessions: agents that do not follow this specification. Variables that hold the same value name one session, which takes the first matching `app` in the Section 10.7 table.
3. Choose by the number of undeclared sessions:

| Undeclared sessions | Current session |
|---|---|
| None | The declared session. If there is none, the program was not started by a known session |
| One | The undeclared session. The declared session, if any, is further out |
| Several | Unknown. Readers that report a session **MUST** report all of them, and **MUST NOT** pick one by a fixed order |

For example, when Claude Code follows this specification and Codex does not, a script sees:

| Nesting | Variables the script sees | Current session |
|---|---|---|
| Claude Code `c1` starts Codex `x1` | `PROGRAM_LINEAGE_ID=c1`, `CODEX_THREAD_ID=x1` | Codex `x1` |
| Codex `x1` starts Claude Code `c1` | `PROGRAM_LINEAGE_ID=c1`, `PROGRAM_LINEAGE_ANCESTORS=codex:x1` | Claude Code `c1` |

Two cases stay invisible. A session cannot remove the variable of an agent that is missing from its copy of Section 10.7. And an agent that starts itself without following this specification overwrites its own variable, so the outer session is lost.

Two cases give a wrong answer:

- **Different copies of Section 10.7.** A session with an older copy does not remove the variable of an agent that was added later. If that agent started the session, a reader with a newer copy takes the agent's session for the current one, although it is further out.
- **Goose's general variable name.** Everything started inside a Goose session inherits `GOOSE_TERMINAL=1` (Section 10.7). If a program there sets its own `AGENT_SESSION_ID`, the value counts as a Goose session, and the cleanup rule removes it. A new shell that runs `goose term init` is one example. Nothing in the environment shows which program set the variable.

Two references with the same `id` name the same session, even if their `app` differs. For example, `claude:c1` from an older launcher is `claude-code:c1`.

These variables are hints, not proof: any program between the session and the reader can change them.

### 10.6 Ancestor List

`PROGRAM_LINEAGE_ANCESTORS` lists the sessions above the current session, outermost first. It lets a script read the chain without opening any files, which matters in sandboxes that block the ledger (Section 11.1).

```text
ancestors = entry *( "," entry )
entry     = session *( "|" session )     ; "|" joins sessions whose order is unknown
session   = app ":" id
```

When Claude Code `c1` starts Codex `x1`, which starts Claude Code `c2`, and only Claude Code follows this specification, a script inside `c2` sees:

```text
PROGRAM_LINEAGE_ANCESTORS=claude-code:c1,codex:x1
PROGRAM_LINEAGE_APP=claude-code
PROGRAM_LINEAGE_ID=c2
```

**Sessions** that export the list build it from the environment they inherited:

1. Start with the inherited `PROGRAM_LINEAGE_ANCESTORS`, add the declared session, then add the undeclared sessions as one entry (Section 10.5), in the order of the Section 10.7 table. Leave out this session itself.
2. If the parent was given explicitly (Section 10.4, steps 2 and 3) and its `id` is not the current session's `id`, use only that parent. Its own ancestors are not known here.
3. If there are no ancestors, or the session has opted out of having a parent, leave the variable unset.
4. If the value is longer than `MAX_ANCESTORS_BYTES` (Section 13), drop entries from the outermost end until it fits.

**Readers:**

- **MUST** treat the list as possibly incomplete at its outermost end. Nothing marks missing sessions.
- **MUST** ignore the whole list if any part is malformed, or if there is no declared session.
- **MUST NOT** read any meaning into the order of sessions joined by `|`.
- get the complete visible chain by adding the declared and undeclared sessions, as in step 1.

### 10.7 Known Agents

These agents export their own session ID, whether or not they follow this specification:

| Agent | `app` | Variable |
|---|---|---|
| Claude Code | `claude-code` | `CLAUDE_CODE_SESSION_ID` |
| Codex | `codex` | `CODEX_THREAD_ID` |
| OpenCode | `opencode` | `OPENCODE_SESSION_ID` |
| Muse | `muse` | `MUSE_SESSION_ID` |
| Pi | `pi` | `PI_SESSION_ID` |
| Antigravity | `antigravity` | `ANTIGRAVITY_CONVERSATION_ID` |
| `borg1` | `borg1` | `BORG1_SESSION_ID` |
| DeepSeek Harness | `deepseek-harness` | `DSH_SESSION_ID` |
| Goose | `goose` | `AGENT_SESSION_ID`, only when `GOOSE_TERMINAL` is `1` |
| Cursor | `cursor` | `CURSOR_CONVERSATION_ID` |
| GitHub Copilot | `github-copilot` | `COPILOT_AGENT_SESSION_ID` |
| Grok Build | `grok-build` | `GROK_SESSION_ID` |
| Kimi Code | `kimi-code` | `KIMI_CODE_SESSION_ID` |
| Qwen Code | `qwen-code` | `QWEN_CODE_SESSION_ID` |
| Hermes Agent | `hermes-agent` | `HERMES_SESSION_ID` |
| Kiro | `kiro` | `KIRO_SESSION_ID` |
| Amp | `amp` | `AMP_CURRENT_THREAD_ID` |
| Factory Droid | `droid` | `FACTORY_SESSION_ID` |

DeepSeek Harness also sets its variable in terminals that a person opens from a session's web page. These count as started by that session.

Goose sets `GOOSE_TERMINAL=1` for the commands a session runs. Its shell integration (`goose term init`) sets only `AGENT_SESSION_ID`, in a person's own shell, and other programs may use that general name too. When `GOOSE_TERMINAL` is not exactly `1`, `AGENT_SESSION_ID` does not count as listed here: readers **MUST** ignore it, and the cleanup rule (Section 10.4) does not remove it. The cleanup rule never removes `GOOSE_TERMINAL`.

By default, a Goose session ID is a date and a number, such as `20260217_5`, so different machines can use the same one. The optional `machine` field tells such sessions apart in records.

In Kiro (seen up to CLI 3.13.0), workflow steps and forked sessions have the ID of the session they came from, not their own.

To add an agent, open a pull request that names the variable and a version that sets it. The list can grow without a new revision of this specification. Programs that start sessions should take a new row before programs that only read, because of the first wrong answer in Section 10.5.

`AI_AGENT` is a different thing. It is an [open proposal](https://github.com/agentsmd/agents.md/issues/136) for a variable that names the agent a command runs under, not the session. Programs **MUST NOT** use it as a session ID, and the cleanup rule does not remove it.

---

## 11. Parent Log Back-Channel & Fallback Ledger

Recording the forward edge (`parent -> child`) in the parent's session log cannot safely be done by having child processes append directly to the parent's log file (the parent holds file locks, owns sequence numbering, or may be a third-party program).

This specification standardizes **one canonical JSON edge record** delivered through three complementary layers:

1. **Layer 1 — In-process creation (`/fork`, `/rewind`, built-in subagents):** The parent already owns its log writer and appends a `child_linked` record directly under its own lock and sequence counter.
2. **Layer 2 — Launcher / pre-assigned `--session-id`:** When an external launcher (such as a cross-tab spinoff script) pre-generates `child_id` and passes `--session-id <child_id>`, it knows `child_id` immediately and notifies the parent (via Layer 3's dropbox and/or `OSC 7601 op=spawn`).
3. **Layer 3 — Atomic file dropbox (`PROGRAM_LINEAGE_NOTIFY_DIR`) + XDG edge ledger fallback:**
   - **Live parent dropbox (`PROGRAM_LINEAGE_NOTIFY_DIR`):**
     - A live parent session creates a private directory (mode `0700`) scoped to that session or tool invocation and exports its absolute path as `PROGRAM_LINEAGE_NOTIFY_DIR`.
     - An inherited dropbox belongs to the declared session (Section 10.5) or, if there is none, to the explicitly given parent. When a child session starts up and its parent owns the dropbox, it atomically writes one JSON edge file (`<unique-id>.json`, mode `0600`, written to a temporary sibling file `.tmp-<unique-id>` and `rename(2)`d into place) into `PROGRAM_LINEAGE_NOTIFY_DIR`.
     - The parent drains `PROGRAM_LINEAGE_NOTIFY_DIR` (on tool completion, periodic watch, and shutdown), validates each file, appends valid edges to its own log as `child_linked` records, and unlinks consumed files.
     - **Dropbox validation rules for parents:**
       - Ignore dotfiles (`.tmp-*`) and subdirectories.
       - Reject symlinks (`O_NOFOLLOW` / `lstat`) and files exceeding `8192` bytes.
       - Reject any JSON edge whose `parent.id` does not match the parent's active session.
       - Enforce a per-turn/per-tool cap (RECOMMENDED: `64` edges per tool call) to prevent dropbox flooding.
   - **Shared user-local XDG fallback ledger:**
     - Path: `${XDG_STATE_HOME:-$HOME/.local/state}/program-lineage/edges.jsonl` (directory mode `0700`, file mode `0600`).
     - When `PROGRAM_LINEAGE_NOTIFY_DIR` is absent (for example: cross-tab spinoff, stopped parent, or a third-party parent like Claude Code/Codex whose log cannot be appended to) or belongs to a session other than the child's parent, the child or launcher appends one newline-terminated canonical JSON edge line to `edges.jsonl` (using `O_APPEND` / advisory lock, keeping each line ≤ `4096` bytes for atomic append safety on POSIX).
     - Implementations **MAY** also mirror every created edge to `edges.jsonl` even when `PROGRAM_LINEAGE_NOTIFY_DIR` is present, so machine-wide session indexers have a single unified feed.

### 11.1 Recording Must Not Break the Program

Lineage is extra information, so a failure to record it is never a failure of the program:

- Failing to write to the dropbox, the ledger, or the terminal **MUST NOT** stop a program, delay it noticeably, or change its exit code. It **MAY** print one line to stderr.
- A program that cannot write to the dropbox **SHOULD** try the ledger.
- A command whose only job is recording, such as `lineage-wrap record-edge`, **SHOULD** report failure through its exit code.

**Agent sandboxes can block the ledger.** In tests on macOS in December 2026, the default sandboxes of Claude Code and of Codex `0.178.0` denied writes to `~/.local/state`. To keep the ledger there, users allow the `program-lineage` folder in the agent's settings: `sandbox.filesystem.allowWrite` in Claude Code, `writable_roots` in Codex. The variables of Section 10 work without this.

---

## 12. Canonical JSON Schemas

All JSON schemas are published under [`schemas/`](schemas/) (JSON Schema Draft 2020-12).

### 12.1 Canonical `LineageEdge` (`PROGRAM_LINEAGE_NOTIFY_DIR/*.json` and `edges.jsonl`)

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
    "machine": "8f2c1b0a9d4e7f6a",
    "cwd": "/home/alice/projects/api",
    "log": "/home/alice/.claude/projects/api/parent-001.jsonl"
  },
  "child": {
    "app": "borg1",
    "id": "019a0000-0000-7000-8000-000000000002",
    "host": "devbox-1",
    "machine": "8f2c1b0a9d4e7f6a",
    "cwd": "/home/alice/projects/api-wt-auth",
    "log": "/home/alice/.borg1/sessions/019a0000-0000-7000-8000-000000000002.jsonl"
  }
}
```

- `v` (integer `1`), `ts_ms` (Unix epoch milliseconds, integer ≥ 1), `rel`, `parent` (`app` + `id`), and `child` (`app` + `id`) are required.
- All locator fields (`at`, `host`, `machine`, `cwd`, `log`) are optional and omitted when unknown.

### 12.2 Parent Log Append Record (`child_linked`)

Recommended append-only JSONL entry for adopting programs' parent session logs:

```json
{
  "type": "child_linked",
  "ts_ms": 1795820001000,
  "rel": "spinoff",
  "parent_at": "42",
  "tool_call_id": "call_019a",
  "child": {
    "app": "codex",
    "id": "019a0000-0000-7000-8000-000000000003",
    "host": "devbox-1",
    "cwd": "/home/alice/projects/api-wt-auth"
  }
}
```

(`parent_at` and `tool_call_id` are optional; host log formats may attach their own outer envelope fields such as `seq`.)

### 12.3 Child Log Header (`parent` object)

Recommended additive field in a child session's log header (or metadata record):

```json
{
  "host": "devbox-1",
  "machine": "8f2c1b0a9d4e7f6a",
  "parent": {
    "rel": "spinoff",
    "app": "claude-code",
    "id": "parent-001",
    "at": "msg_42",
    "host": "devbox-1",
    "cwd": "/home/alice/projects/api",
    "log": "/home/alice/.claude/projects/api/parent-001.jsonl"
  }
}
```

---

## 13. Limits

| Limit | Value | Scope |
|---|---|---|
| `MAX_SEQUENCE_BYTES` | `4096` bytes | Complete `OSC 7601` (or `OSC 7602`) sequence from `ESC ]` through `ST` |
| `MAX_KEY_BYTES` | `32` bytes | Key name (`[a-z_]{1,32}`) |
| `MAX_APP_BYTES` | `32` bytes | `app`, `parent_app`, `child_app` |
| `MAX_ID_BYTES` | `128` bytes | `id`, `parent_id`, `child_id` |
| `MAX_REL_BYTES` | `32` bytes | `rel` |
| `MAX_AT_BYTES` | `128` bytes | `at`, `parent_at` |
| `MAX_HOST_BYTES` | `253` bytes | `host`, `parent_host`, `child_host` (RFC 1035 max hostname) |
| `MAX_MACHINE_BYTES` | `128` bytes | `machine`, `parent_machine`, `child_machine` |
| `MAX_PATH_DECODED_BYTES` | `1024` bytes | Decoded UTF-8 bytes of `cwd`, `log`, `parent_cwd`, `parent_log`, `child_cwd`, `child_log` |
| `MAX_NOTIFY_FILE_BYTES` | `8192` bytes | Maximum size of a single JSON edge file in `PROGRAM_LINEAGE_NOTIFY_DIR` |
| `MAX_ANCESTORS_BYTES` | `4096` bytes | Value of `PROGRAM_LINEAGE_ANCESTORS` |
| `MAX_LEDGER_LINE_BYTES` | `4096` bytes | Recommended maximum byte length of a single line in `edges.jsonl` |

---

## 14. Relationship to Other Approaches

See [`docs/PRIOR-ART.md`](docs/PRIOR-ART.md) for a full comparison. Briefly:

- **OSC 7501 (*Program Status*) & OSC 7577 (*Program Resume*):** `OSC 7601` deliberately shares their colon `key=value` + Standard Base64 wire style, strict limits, and control-char ban, and pairs with them cleanly: `7501` reports *what a pane is doing*, `7577` reports *how to restart it*, and `7601` reports *which session it is and how it relates to other sessions*.
- **OSC 7 (*Working Directory*):** Reports the shell's current directory (`file://host/path`) but carries no session identity, parent link, or log path.
- **OSC 3008 (*systemd Hierarchical Context Signalling*):** Models a *single-PTY nested execution stack* (`shell -> ssh -> container -> command`), not durable cross-tab/cross-agent conversation trees (forks, rewinds, spinoffs).
- **W3C Trace Context (`TRACEPARENT`) & OpenTelemetry GenAI:** Inspired the inherit-as-parent / overwrite-with-self lifecycle and distinction between direct spawns and non-hierarchical links, adapted here for local terminals, human-readable POSIX shell hooks, and durable JSONL session logs.

---

## 15. Examples

### 15.1 Root Session Startup (`op=set`)

```text
ESC ] 7601 ; op=set:app=borg1:id=019a0000-0000-7000-8000-000000000002:host=devbox-1:cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBp ESC \
```

### 15.2 Cross-Agent Spinoff Child (`op=set` with Parent)

Parent is Claude Code (`parent-001` at `msg_42`, `/home/alice/projects/api`); child is `borg1` in a new worktree (`/home/alice/projects/api-wt-auth`):

```text
ESC ] 7601 ; op=set:app=borg1:id=019a0000-0000-7000-8000-000000000002:host=devbox-1:cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBpLXd0LWF1dGg=:log=L2hvbWUvYWxpY2UvLmJvcmcxL3Nlc3Npb25zLzAxOWEwMDAwLTAwMDAtNzAwMC04MDAwLTAwMDAwMDAwMDAwMi5qc29ubA==:parent_app=claude-code:parent_id=parent-001:rel=spinoff:parent_at=msg_42:parent_host=devbox-1:parent_cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBp:parent_log=L2hvbWUvYWxpY2UvLmNsYXVkZS9wcm9qZWN0cy9hcGkvcGFyZW50LTAwMS5qc29ubA== ESC \
```

### 15.3 Parent Announcing an Outgoing Spawn (`op=spawn`)

```text
ESC ] 7601 ; op=spawn:app=borg1:id=019a0000-0000-7000-8000-000000000002:child_app=codex:child_id=019a0000-0000-7000-8000-000000000003:rel=spawn:at=43:child_cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBpLXd0LWF1dGg= ESC \
```

### 15.4 Session Exit (`op=clear`)

```text
ESC ] 7601 ; op=clear ESC \
```

---

## 16. Revision History

| Revision | Date | Notes |
|---|---|---|
| `0.2` | `2026-12-27` | **Breaking:** environment variables renamed from `LINEAGE_*` to `PROGRAM_LINEAGE_*`; the old names are not read. Sessions must remove other known agents' session variables (10.4). Programs without a session pass lineage through (10.4). Added how to find the current session (10.5), `PROGRAM_LINEAGE_ANCESTORS` (10.6), the known-agent table (10.7), partial adoption (1.1), and the rule that recording never breaks a program (11.1). Sessions are compared by `id` alone, including in the dropbox check (10.5, 11). An inherited dropbox is used only when it belongs to the child's parent (11). Launchers must not set parent variables for programs that do not follow the specification (10.2). Claude Code's `app` is `claude-code`. `OSC 7601` syntax and the JSON records are unchanged. The rows from DeepSeek Harness on were added to the known-agent table later (10.7). |
| `0.1` | `2026-11-27` | Initial draft specification (`OSC 7601`, `LINEAGE_*` env/CLI contract, `LINEAGE_NOTIFY_DIR` dropbox, XDG `edges.jsonl`, canonical JSON schemas, and companion `OSC 7602`) |
