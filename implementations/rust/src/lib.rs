//! Reference implementation of the **Program Lineage Protocol** (`OSC 7601`)
//! and **Authenticated Program Lineage Protocol** (`OSC 7602`).
//!
//! Covers all four cooperating layers from `SPEC.md` and `SPEC-7602.md`:
//! - [`osc7601`]: Unauthenticated core wire encoder, parser, and stateful emitter
//! - [`osc7602`]: Authenticated `OSC 7602` (`OSC7602_TOKEN` + SHA-256 MAC) and
//!   terminal-side pane lock-on-verify state machine
//! - [`env`]: `PROGRAM_LINEAGE_*` / `PROGRAM_LINEAGE_PARENT_*` handoff resolution and scrub-all
//! - [`edge`]: Canonical `LineageEdge` / `ChildLinked` / `ChildHeader` schemas,
//!   atomic `PROGRAM_LINEAGE_NOTIFY_DIR` dropbox, and XDG `edges.jsonl` ledger
//!
//! # Quick Example
//!
//! ```rust
//! use osc7601::{
//!     ParentRef, REL_SPINOFF, SessionRef,
//!     osc7601::{LineageEmitter, Message, SetPayload},
//! };
//!
//! let child = SessionRef::new("borg1", "019a0000-0000-7000-8000-000000000002")
//!     .with_host("devbox-1")
//!     .with_cwd("/home/alice/projects/api-wt-auth");
//! let parent = ParentRef::new(REL_SPINOFF, SessionRef::new("claude-code", "parent-001"))
//!     .with_at("msg_42");
//!
//! let mut out = Vec::new();
//! let mut emitter = LineageEmitter::new(true);
//! emitter.emit_set(&SetPayload::new(child).with_parent(parent), &mut out)?;
//!
//! let wire = String::from_utf8(out)?;
//! assert!(matches!(Message::parse(&wire)?, Message::Set(_)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod edge;
pub mod env;
pub mod osc7601;
pub mod osc7602;

use std::fmt;

use serde::{Deserialize, Serialize};

/// Hard spec cap on complete `OSC 7601` / `OSC 7602` sequence length (bytes).
pub const MAX_SEQUENCE_BYTES: usize = 4096;
/// Maximum key name length in bytes (`[a-z_]{1,32}`).
pub const MAX_KEY_BYTES: usize = 32;
/// Maximum `app` length in bytes (`[A-Za-z0-9_.+-]{1,32}`).
pub const MAX_APP_BYTES: usize = 32;
/// Maximum session `id` length in bytes (`[A-Za-z0-9_.+-]{1,128}`).
pub const MAX_ID_BYTES: usize = 128;
/// Maximum `rel` length in bytes (`[a-z][a-z0-9_-]{0,31}`).
pub const MAX_REL_BYTES: usize = 32;
/// Maximum opaque checkpoint `at` length in bytes (`[A-Za-z0-9_.+-]{1,128}`).
pub const MAX_AT_BYTES: usize = 128;
/// Maximum `host` length in bytes (`[A-Za-z0-9._-]{1,253}`).
pub const MAX_HOST_BYTES: usize = 253;
/// Maximum `machine` length in bytes (`[A-Za-z0-9_.+-]{1,128}`).
pub const MAX_MACHINE_BYTES: usize = 128;
/// Maximum decoded UTF-8 byte length of `cwd` / `log` paths.
pub const MAX_PATH_DECODED_BYTES: usize = 1024;
/// Maximum size of a single JSON edge file in `PROGRAM_LINEAGE_NOTIFY_DIR`.
pub const MAX_NOTIFY_FILE_BYTES: usize = 8192;
/// Maximum byte length of `PROGRAM_LINEAGE_ANCESTORS`.
pub const MAX_ANCESTORS_BYTES: usize = 4096;
/// Recommended maximum byte length of a single JSONL line in `edges.jsonl`.
pub const MAX_LEDGER_LINE_BYTES: usize = 4096;

/// Standard `rel`: branched copy of parent's history.
pub const REL_FORK: &str = "fork";
/// Standard `rel`: branched from an earlier checkpoint in parent.
pub const REL_REWIND: &str = "rewind";
/// Standard `rel`: direct child, subagent, or nested invocation.
pub const REL_SPAWN: &str = "spawn";
/// Standard `rel`: fresh side session in a separate tab/worktree with a brief.
pub const REL_SPINOFF: &str = "spinoff";
/// Standard `rel`: fresh continuation session carrying forward parent's goal.
pub const REL_HANDOFF: &str = "handoff";

/// Returns `true` for forbidden control characters: C0 (`U+0000..=U+001F`),
/// DEL (`U+007F`), and C1 (`U+0080..=U+009F`).
pub const fn is_forbidden_control(ch: char) -> bool {
    let cp = ch as u32;
    cp <= 0x1F || cp == 0x7F || (cp >= 0x80 && cp <= 0x9F)
}

/// Validation failure for shared Program Lineage data model fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    InvalidApp(String),
    InvalidId(String),
    InvalidRel(String),
    InvalidAt(String),
    InvalidHost(String),
    InvalidMachine(String),
    InvalidPath {
        field: &'static str,
        reason: &'static str,
    },
    InvalidKey(String),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidationError::InvalidApp(v) => write!(f, "invalid app identifier: {v:?}"),
            ValidationError::InvalidId(v) => write!(f, "invalid session id: {v:?}"),
            ValidationError::InvalidRel(v) => write!(f, "invalid lineage rel: {v:?}"),
            ValidationError::InvalidAt(v) => write!(f, "invalid checkpoint at token: {v:?}"),
            ValidationError::InvalidHost(v) => write!(f, "invalid host identifier: {v:?}"),
            ValidationError::InvalidMachine(v) => write!(f, "invalid machine identifier: {v:?}"),
            ValidationError::InvalidPath { field, reason } => {
                write!(f, "invalid {field}: {reason}")
            }
            ValidationError::InvalidKey(k) => write!(f, "invalid key name: {k:?}"),
        }
    }
}

impl std::error::Error for ValidationError {}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-')
}

/// Validates an OSC key name (`[a-z_]{1,32}`).
pub fn validate_key(key: &str) -> Result<(), ValidationError> {
    if key.is_empty()
        || key.len() > MAX_KEY_BYTES
        || !key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return Err(ValidationError::InvalidKey(key.to_string()));
    }
    Ok(())
}

/// Validates `app` (`[A-Za-z0-9_.+-]{1,32}`).
pub fn validate_app(app: &str) -> Result<(), ValidationError> {
    if app.is_empty() || app.len() > MAX_APP_BYTES || !app.bytes().all(is_token_byte) {
        return Err(ValidationError::InvalidApp(app.to_string()));
    }
    Ok(())
}

/// Validates session `id` (`[A-Za-z0-9_.+-]{1,128}`).
pub fn validate_id(id: &str) -> Result<(), ValidationError> {
    if id.is_empty() || id.len() > MAX_ID_BYTES || !id.bytes().all(is_token_byte) {
        return Err(ValidationError::InvalidId(id.to_string()));
    }
    Ok(())
}

/// Validates `rel` (`[a-z][a-z0-9_-]{0,31}`).
pub fn validate_rel(rel: &str) -> Result<(), ValidationError> {
    let bytes = rel.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_REL_BYTES || !bytes[0].is_ascii_lowercase() {
        return Err(ValidationError::InvalidRel(rel.to_string()));
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(ValidationError::InvalidRel(rel.to_string()));
    }
    Ok(())
}

/// Validates opaque checkpoint `at` (`[A-Za-z0-9_.+-]{1,128}`).
pub fn validate_at(at: &str) -> Result<(), ValidationError> {
    if at.is_empty() || at.len() > MAX_AT_BYTES || !at.bytes().all(is_token_byte) {
        return Err(ValidationError::InvalidAt(at.to_string()));
    }
    Ok(())
}

/// Validates `host` (`[A-Za-z0-9._-]{1,253}`).
pub fn validate_host(host: &str) -> Result<(), ValidationError> {
    if host.is_empty()
        || host.len() > MAX_HOST_BYTES
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(ValidationError::InvalidHost(host.to_string()));
    }
    Ok(())
}

/// Validates `machine` (`[A-Za-z0-9_.+-]{1,128}`).
pub fn validate_machine(machine: &str) -> Result<(), ValidationError> {
    if machine.is_empty()
        || machine.len() > MAX_MACHINE_BYTES
        || !machine.bytes().all(is_token_byte)
    {
        return Err(ValidationError::InvalidMachine(machine.to_string()));
    }
    Ok(())
}

/// Validates a UTF-8 `cwd` or `log` path (`1..=1024` bytes, no C0/DEL/C1 controls).
pub fn validate_path(field: &'static str, path: &str) -> Result<(), ValidationError> {
    if path.is_empty() {
        return Err(ValidationError::InvalidPath {
            field,
            reason: "must not be empty",
        });
    }
    if path.len() > MAX_PATH_DECODED_BYTES {
        return Err(ValidationError::InvalidPath {
            field,
            reason: "exceeds 1024 UTF-8 bytes",
        });
    }
    if path.chars().any(is_forbidden_control) {
        return Err(ValidationError::InvalidPath {
            field,
            reason: "contains forbidden control character",
        });
    }
    Ok(())
}

/// Cross-agent session reference: required `(app, id)` plus optional locators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRef {
    pub app: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

impl SessionRef {
    /// Creates a minimal session reference with required `app` and `id`.
    pub fn new(app: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            app: app.into(),
            id: id.into(),
            at: None,
            host: None,
            machine: None,
            cwd: None,
            log: None,
        }
    }

    pub fn with_at(mut self, at: impl Into<String>) -> Self {
        self.at = Some(at.into());
        self
    }

    pub fn with_host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    pub fn with_machine(mut self, machine: impl Into<String>) -> Self {
        self.machine = Some(machine.into());
        self
    }

    pub fn with_cwd(mut self, cwd: impl Into<String>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    pub fn with_log(mut self, log: impl Into<String>) -> Self {
        self.log = Some(log.into());
        self
    }

    /// Validates all required and optional fields against `SPEC.md`.
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_app(&self.app)?;
        validate_id(&self.id)?;
        if let Some(at) = &self.at {
            validate_at(at)?;
        }
        if let Some(host) = &self.host {
            validate_host(host)?;
        }
        if let Some(machine) = &self.machine {
            validate_machine(machine)?;
        }
        if let Some(cwd) = &self.cwd {
            validate_path("cwd", cwd)?;
        }
        if let Some(log) = &self.log {
            validate_path("log", log)?;
        }
        Ok(())
    }
}

/// Parent reference attaching a relationship `rel` to a [`SessionRef`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentRef {
    pub rel: String,
    #[serde(flatten)]
    pub session: SessionRef,
}

impl ParentRef {
    pub fn new(rel: impl Into<String>, session: SessionRef) -> Self {
        Self {
            rel: rel.into(),
            session,
        }
    }

    pub fn with_at(mut self, at: impl Into<String>) -> Self {
        self.session.at = Some(at.into());
        self
    }

    pub fn with_host(mut self, host: impl Into<String>) -> Self {
        self.session.host = Some(host.into());
        self
    }

    pub fn with_machine(mut self, machine: impl Into<String>) -> Self {
        self.session.machine = Some(machine.into());
        self
    }

    pub fn with_cwd(mut self, cwd: impl Into<String>) -> Self {
        self.session.cwd = Some(cwd.into());
        self
    }

    pub fn with_log(mut self, log: impl Into<String>) -> Self {
        self.session.log = Some(log.into());
        self
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_rel(&self.rel)?;
        self.session.validate()
    }
}
