//! Canonical JSON edge records (`LineageEdge`, `ChildLinked`, `ChildHeader`),
//! atomic `PROGRAM_LINEAGE_NOTIFY_DIR` dropbox writer/drainer, and shared XDG
//! `edges.jsonl` ledger (`SPEC.md` §11–§12).

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{
    MAX_LEDGER_LINE_BYTES, MAX_NOTIFY_FILE_BYTES, ParentRef, SessionRef, ValidationError,
    is_forbidden_control, validate_at, validate_host, validate_machine, validate_rel,
};

/// Current canonical `LineageEdge` schema version.
pub const EDGE_SCHEMA_VERSION: u32 = 1;
/// Default parent-dropbox edge drain cap per tool call (`SPEC.md` §11).
pub const DEFAULT_MAX_DRAIN_EDGES: usize = 64;

static FILE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Errors validating or persisting lineage edge records.
#[derive(Debug)]
pub enum EdgeError {
    UnsupportedVersion(u32),
    InvalidTimestamp,
    InvalidRecordType(String),
    InvalidToolCallId,
    LineTooLong(usize),
    Validation(ValidationError),
    Json(serde_json::Error),
    Io(io::Error),
}

impl From<ValidationError> for EdgeError {
    fn from(e: ValidationError) -> Self {
        EdgeError::Validation(e)
    }
}

impl From<serde_json::Error> for EdgeError {
    fn from(e: serde_json::Error) -> Self {
        EdgeError::Json(e)
    }
}

impl From<io::Error> for EdgeError {
    fn from(e: io::Error) -> Self {
        EdgeError::Io(e)
    }
}

impl fmt::Display for EdgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EdgeError::UnsupportedVersion(v) => write!(f, "unsupported edge schema version: {v}"),
            EdgeError::InvalidTimestamp => write!(f, "ts_ms must be >= 1"),
            EdgeError::InvalidRecordType(t) => {
                write!(f, "expected type \"child_linked\", got {t:?}")
            }
            EdgeError::InvalidToolCallId => write!(f, "invalid tool_call_id"),
            EdgeError::LineTooLong(len) => write!(
                f,
                "serialized edge line length {len} exceeds maximum {MAX_LEDGER_LINE_BYTES}"
            ),
            EdgeError::Validation(e) => write!(f, "{e}"),
            EdgeError::Json(e) => write!(f, "JSON error: {e}"),
            EdgeError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for EdgeError {}

/// Canonical parent→child edge (`PROGRAM_LINEAGE_NOTIFY_DIR/*.json` and `edges.jsonl`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineageEdge {
    pub v: u32,
    pub ts_ms: u64,
    pub rel: String,
    pub parent: SessionRef,
    pub child: SessionRef,
}

impl LineageEdge {
    pub fn new(ts_ms: u64, rel: impl Into<String>, parent: SessionRef, child: SessionRef) -> Self {
        Self {
            v: EDGE_SCHEMA_VERSION,
            ts_ms,
            rel: rel.into(),
            parent,
            child,
        }
    }

    pub fn validate(&self) -> Result<(), EdgeError> {
        if self.v != EDGE_SCHEMA_VERSION {
            return Err(EdgeError::UnsupportedVersion(self.v));
        }
        if self.ts_ms == 0 {
            return Err(EdgeError::InvalidTimestamp);
        }
        validate_rel(&self.rel)?;
        self.parent.validate()?;
        self.child.validate()?;
        Ok(())
    }

    /// Converts this edge into a parent-log [`ChildLinked`] record.
    pub fn to_child_linked(&self, tool_call_id: Option<String>) -> ChildLinked {
        ChildLinked {
            record_type: "child_linked".to_string(),
            ts_ms: Some(self.ts_ms),
            rel: self.rel.clone(),
            parent_at: self.parent.at.clone(),
            tool_call_id,
            child: self.child.clone(),
        }
    }
}

/// Recommended append-only parent log record (`SPEC.md` §12.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildLinked {
    #[serde(rename = "type")]
    pub record_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts_ms: Option<u64>,
    pub rel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub child: SessionRef,
}

impl ChildLinked {
    pub fn validate(&self) -> Result<(), EdgeError> {
        if self.record_type != "child_linked" {
            return Err(EdgeError::InvalidRecordType(self.record_type.clone()));
        }
        if let Some(ts) = self.ts_ms
            && ts == 0
        {
            return Err(EdgeError::InvalidTimestamp);
        }
        validate_rel(&self.rel)?;
        if let Some(at) = &self.parent_at {
            validate_at(at)?;
        }
        if let Some(tcid) = &self.tool_call_id
            && (tcid.is_empty() || tcid.len() > 128 || tcid.chars().any(is_forbidden_control))
        {
            return Err(EdgeError::InvalidToolCallId);
        }
        self.child.validate()?;
        Ok(())
    }
}

/// Recommended additive child log header fields (`SPEC.md` §12.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildHeader {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ParentRef>,
}

impl ChildHeader {
    pub fn validate(&self) -> Result<(), EdgeError> {
        if let Some(host) = &self.host {
            validate_host(host)?;
        }
        if let Some(machine) = &self.machine {
            validate_machine(machine)?;
        }
        if let Some(parent) = &self.parent {
            parent.validate()?;
        }
        Ok(())
    }
}

/// Creates a private `0700` directory (for `PROGRAM_LINEAGE_NOTIFY_DIR` or XDG state).
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Atomically writes one validated [`LineageEdge`] into a parent's
/// `PROGRAM_LINEAGE_NOTIFY_DIR` using a sibling `.tmp-*` file and `rename(2)`.
pub fn write_notify_edge(dir: &Path, edge: &LineageEdge) -> Result<PathBuf, EdgeError> {
    edge.validate()?;
    let json = serde_json::to_string(edge)?;
    if json.len() + 1 > MAX_NOTIFY_FILE_BYTES {
        return Err(EdgeError::LineTooLong(json.len() + 1));
    }

    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let stem = format!("{now_ns}-{pid}-{seq}");
    let tmp_path = dir.join(format!(".tmp-{stem}"));
    let final_path = dir.join(format!("{stem}.json"));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts.open(&tmp_path)?;
    file.write_all(json.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    drop(file);

    fs::rename(&tmp_path, &final_path)?;
    Ok(final_path)
}

/// Drains `PROGRAM_LINEAGE_NOTIFY_DIR`, returning validated edges matching
/// `(expected_parent_app, expected_parent_id)` up to `max_edges`.
///
/// Follows `SPEC.md` §11 dropbox security rules:
/// - ignores dotfiles (`.tmp-*`) and subdirectories,
/// - rejects symlinks and files exceeding [`MAX_NOTIFY_FILE_BYTES`],
/// - rejects invalid JSON or mismatched parent identity,
/// - unlinks processed files.
pub fn drain_notify_dir(
    dir: &Path,
    expected_parent_app: &str,
    expected_parent_id: &str,
    max_edges: usize,
) -> io::Result<Vec<LineageEdge>> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if name_str.starts_with('.') || !name_str.ends_with(".json") {
            continue;
        }
        entries.push(entry.path());
    }
    entries.sort();

    let mut accepted = Vec::new();
    for path in entries {
        if accepted.len() >= max_edges {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            continue;
        }
        if meta.len() > MAX_NOTIFY_FILE_BYTES as u64 {
            let _ = fs::remove_file(&path);
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let _ = fs::remove_file(&path);
        if bytes.len() > MAX_NOTIFY_FILE_BYTES {
            continue;
        }
        let Ok(edge) = serde_json::from_slice::<LineageEdge>(&bytes) else {
            continue;
        };
        if edge.validate().is_ok()
            && edge.parent.app == expected_parent_app
            && edge.parent.id == expected_parent_id
        {
            accepted.push(edge);
        }
    }
    Ok(accepted)
}

/// Resolves the default XDG fallback ledger path:
/// `${XDG_STATE_HOME:-$HOME/.local/state}/program-lineage/edges.jsonl`.
pub fn default_ledger_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        return Some(
            PathBuf::from(xdg)
                .join("program-lineage")
                .join("edges.jsonl"),
        );
    }
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("program-lineage")
            .join("edges.jsonl"),
    )
}

/// Appends one validated [`LineageEdge`] line to an `edges.jsonl` ledger file
/// (creating the parent directory `0700` and file `0600` on Unix).
pub fn append_ledger_edge(path: &Path, edge: &LineageEdge) -> Result<(), EdgeError> {
    edge.validate()?;
    let mut line = serde_json::to_string(edge)?;
    line.push('\n');
    if line.len() > MAX_LEDGER_LINE_BYTES {
        return Err(EdgeError::LineTooLong(line.len()));
    }
    if let Some(parent) = path.parent() {
        create_private_dir(parent)?;
    }

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(line.as_bytes())?;
    file.flush()?;
    Ok(())
}

/// Reads all valid [`LineageEdge`] lines from an `edges.jsonl` ledger file,
/// skipping blank or corrupted lines.
pub fn read_ledger_edges(path: &Path) -> io::Result<Vec<LineageEdge>> {
    let file = fs::File::open(path)?;
    let reader = BufReader::new(file);
    let mut edges = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(edge) = serde_json::from_str::<LineageEdge>(&line)
            && edge.validate().is_ok()
        {
            edges.push(edge);
        }
    }
    Ok(edges)
}
