# `osc7601` (Rust Reference Crate)

Pure-Rust, zero-internal-dependency reference implementation of:

- **OSC 7601** ([`SPEC.md`](../../SPEC.md)) — Program Lineage Protocol encoder, parser, and stateful `LineageEmitter`
- **OSC 7602** ([`SPEC-7602.md`](../../SPEC-7602.md)) — Authenticated Program Lineage `AuthToken`, SHA-256 MAC encoder/verifier, `AutoEmitter`, and terminal-side `PaneState` lock-on-verify state machine
- **`PROGRAM_LINEAGE_*` Process Handoff** — Precedence resolver (`CLI > PROGRAM_LINEAGE_PARENT_* > current session`), current-session lookup, `PROGRAM_LINEAGE_ANCESTORS` builder and parser, and scrub-all child environment builder
- **Parent Dropbox & XDG Ledger** — Canonical `LineageEdge`, `ChildLinked`, and `ChildHeader` types, atomic `PROGRAM_LINEAGE_NOTIFY_DIR` writer/drainer, and `$XDG_STATE_HOME/program-lineage/edges.jsonl` ledger

## Quick Example

```rust
use osc7601::{
    ParentRef, REL_SPINOFF, SessionRef,
    osc7601::{LineageEmitter, Message, SetPayload},
};

let child = SessionRef::new("borg1", "019a0000-0000-7000-8000-000000000002")
    .with_host("devbox-1")
    .with_cwd("/home/alice/projects/api-wt-auth");

let parent = ParentRef::new(REL_SPINOFF, SessionRef::new("claude-code", "parent-001"))
    .with_at("msg_42");

let mut out = Vec::new();
let mut emitter = LineageEmitter::new(true);
emitter.emit_set(&SetPayload::new(child).with_parent(parent), &mut out)?;

let wire = String::from_utf8(out)?;
assert!(matches!(Message::parse(&wire)?, Message::Set(_)));
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Verification

```sh
cargo test --all-targets
cargo test --doc
```

`tests/vectors.rs` verifies every valid and invalid fixture in [`../../test-vectors/`](../../test-vectors/).
