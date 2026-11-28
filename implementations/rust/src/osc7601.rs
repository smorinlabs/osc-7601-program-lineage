//! **OSC 7601** (*Program Lineage Protocol*, rev 0.1) encoder, parser, and
//! stateful emitter.

use std::collections::HashSet;
use std::fmt;
use std::io::{self, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;

use crate::{
    MAX_SEQUENCE_BYTES, ParentRef, SessionRef, ValidationError, is_forbidden_control, validate_app,
    validate_at, validate_host, validate_id, validate_key, validate_machine, validate_path,
    validate_rel,
};

/// OSC 7601 sequence prefix (`ESC ] 7601 ;`).
pub const OSC_PREFIX: &str = "\x1b]7601;";
/// String Terminator (`ESC \`).
pub const ST: &str = "\x1b\\";
/// Optional feature-detection query (`ESC ] 7601 ; ? ESC \`).
pub const FEATURE_QUERY: &str = "\x1b]7601;?\x1b\\";

/// Encoding or parsing error for an `OSC 7601` sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Osc7601Error {
    InvalidEnvelope(&'static str),
    SequenceTooLong(usize),
    MalformedPair(String),
    DuplicateKey(String),
    MissingKey(&'static str),
    UnknownOp(String),
    IncompleteParent,
    InvalidBase64(&'static str),
    InvalidUtf8(&'static str),
    ForbiddenControlInValue(String),
    Validation(ValidationError),
}

impl From<ValidationError> for Osc7601Error {
    fn from(err: ValidationError) -> Self {
        Osc7601Error::Validation(err)
    }
}

impl fmt::Display for Osc7601Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Osc7601Error::InvalidEnvelope(msg) => write!(f, "invalid OSC 7601 envelope: {msg}"),
            Osc7601Error::SequenceTooLong(len) => write!(
                f,
                "OSC 7601 sequence length {len} exceeds maximum {MAX_SEQUENCE_BYTES}"
            ),
            Osc7601Error::MalformedPair(p) => write!(f, "malformed OSC 7601 pair: {p:?}"),
            Osc7601Error::DuplicateKey(k) => write!(f, "duplicate OSC 7601 key: {k:?}"),
            Osc7601Error::MissingKey(k) => write!(f, "missing required OSC 7601 key: {k}"),
            Osc7601Error::UnknownOp(op) => write!(f, "unknown OSC 7601 op: {op:?}"),
            Osc7601Error::IncompleteParent => {
                write!(f, "parent fields require parent_app, parent_id, and rel")
            }
            Osc7601Error::InvalidBase64(k) => write!(f, "invalid standard base64 in {k}"),
            Osc7601Error::InvalidUtf8(k) => write!(f, "decoded {k} is not valid UTF-8"),
            Osc7601Error::ForbiddenControlInValue(k) => {
                write!(f, "forbidden control character in {k}")
            }
            Osc7601Error::Validation(e) => write!(f, "OSC 7601 validation error: {e}"),
        }
    }
}

impl std::error::Error for Osc7601Error {}

/// Payload for `op=set` (full-replacement pane session & optional parent).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetPayload {
    pub session: SessionRef,
    pub parent: Option<ParentRef>,
}

impl SetPayload {
    pub fn new(session: SessionRef) -> Self {
        Self {
            session,
            parent: None,
        }
    }

    pub fn with_parent(mut self, parent: ParentRef) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn validate(&self) -> Result<(), Osc7601Error> {
        self.session.validate()?;
        if let Some(parent) = &self.parent {
            parent.validate()?;
        }
        Ok(())
    }
}

/// Payload for `op=spawn` (outgoing parent→child announcement).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnPayload {
    pub parent_app: String,
    pub parent_id: String,
    pub child_app: String,
    pub child_id: Option<String>,
    pub rel: String,
    pub at: Option<String>,
    pub child_host: Option<String>,
    pub child_machine: Option<String>,
    pub child_cwd: Option<String>,
    pub child_log: Option<String>,
}

impl SpawnPayload {
    pub fn new(
        parent_app: impl Into<String>,
        parent_id: impl Into<String>,
        child_app: impl Into<String>,
        rel: impl Into<String>,
    ) -> Self {
        Self {
            parent_app: parent_app.into(),
            parent_id: parent_id.into(),
            child_app: child_app.into(),
            child_id: None,
            rel: rel.into(),
            at: None,
            child_host: None,
            child_machine: None,
            child_cwd: None,
            child_log: None,
        }
    }

    pub fn with_child_id(mut self, child_id: impl Into<String>) -> Self {
        self.child_id = Some(child_id.into());
        self
    }

    pub fn with_at(mut self, at: impl Into<String>) -> Self {
        self.at = Some(at.into());
        self
    }

    pub fn with_child_host(mut self, host: impl Into<String>) -> Self {
        self.child_host = Some(host.into());
        self
    }

    pub fn with_child_machine(mut self, machine: impl Into<String>) -> Self {
        self.child_machine = Some(machine.into());
        self
    }

    pub fn with_child_cwd(mut self, cwd: impl Into<String>) -> Self {
        self.child_cwd = Some(cwd.into());
        self
    }

    pub fn with_child_log(mut self, log: impl Into<String>) -> Self {
        self.child_log = Some(log.into());
        self
    }

    pub fn validate(&self) -> Result<(), Osc7601Error> {
        validate_app(&self.parent_app)?;
        validate_id(&self.parent_id)?;
        validate_app(&self.child_app)?;
        validate_rel(&self.rel)?;
        if let Some(id) = &self.child_id {
            validate_id(id)?;
        }
        if let Some(at) = &self.at {
            validate_at(at)?;
        }
        if let Some(host) = &self.child_host {
            validate_host(host)?;
        }
        if let Some(machine) = &self.child_machine {
            validate_machine(machine)?;
        }
        if let Some(cwd) = &self.child_cwd {
            validate_path("child_cwd", cwd)?;
        }
        if let Some(log) = &self.child_log {
            validate_path("child_log", log)?;
        }
        Ok(())
    }
}

/// Payload for `op=clear`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClearPayload {
    pub app: Option<String>,
    pub id: Option<String>,
}

impl ClearPayload {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn for_session(app: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            app: Some(app.into()),
            id: Some(id.into()),
        }
    }

    pub fn validate(&self) -> Result<(), Osc7601Error> {
        if let Some(app) = &self.app {
            validate_app(app)?;
        }
        if let Some(id) = &self.id {
            validate_id(id)?;
        }
        Ok(())
    }
}

/// Any parsed or encodable `OSC 7601` message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Query,
    Set(SetPayload),
    Spawn(SpawnPayload),
    Clear(ClearPayload),
}

impl Message {
    /// Encodes the inner `key=value[:...]` body (without `ESC ] 7601 ;` or `ST`).
    /// Shared directly by [`crate::osc7602`].
    pub fn encode_body(&self) -> Result<String, Osc7601Error> {
        match self {
            Message::Query => Ok("?".to_string()),
            Message::Set(p) => {
                p.validate()?;
                let mut body = format!("op=set:app={}:id={}", p.session.app, p.session.id);
                if let Some(host) = &p.session.host {
                    body.push_str(":host=");
                    body.push_str(host);
                }
                if let Some(machine) = &p.session.machine {
                    body.push_str(":machine=");
                    body.push_str(machine);
                }
                if let Some(cwd) = &p.session.cwd {
                    body.push_str(":cwd=");
                    body.push_str(&BASE64_STD.encode(cwd.as_bytes()));
                }
                if let Some(log) = &p.session.log {
                    body.push_str(":log=");
                    body.push_str(&BASE64_STD.encode(log.as_bytes()));
                }
                if let Some(parent) = &p.parent {
                    body.push_str(":parent_app=");
                    body.push_str(&parent.session.app);
                    body.push_str(":parent_id=");
                    body.push_str(&parent.session.id);
                    body.push_str(":rel=");
                    body.push_str(&parent.rel);
                    if let Some(at) = &parent.session.at {
                        body.push_str(":parent_at=");
                        body.push_str(at);
                    }
                    if let Some(host) = &parent.session.host {
                        body.push_str(":parent_host=");
                        body.push_str(host);
                    }
                    if let Some(machine) = &parent.session.machine {
                        body.push_str(":parent_machine=");
                        body.push_str(machine);
                    }
                    if let Some(cwd) = &parent.session.cwd {
                        body.push_str(":parent_cwd=");
                        body.push_str(&BASE64_STD.encode(cwd.as_bytes()));
                    }
                    if let Some(log) = &parent.session.log {
                        body.push_str(":parent_log=");
                        body.push_str(&BASE64_STD.encode(log.as_bytes()));
                    }
                }
                Ok(body)
            }
            Message::Spawn(p) => {
                p.validate()?;
                let mut body = format!(
                    "op=spawn:app={}:id={}:child_app={}",
                    p.parent_app, p.parent_id, p.child_app
                );
                if let Some(child_id) = &p.child_id {
                    body.push_str(":child_id=");
                    body.push_str(child_id);
                }
                body.push_str(":rel=");
                body.push_str(&p.rel);
                if let Some(at) = &p.at {
                    body.push_str(":at=");
                    body.push_str(at);
                }
                if let Some(host) = &p.child_host {
                    body.push_str(":child_host=");
                    body.push_str(host);
                }
                if let Some(machine) = &p.child_machine {
                    body.push_str(":child_machine=");
                    body.push_str(machine);
                }
                if let Some(cwd) = &p.child_cwd {
                    body.push_str(":child_cwd=");
                    body.push_str(&BASE64_STD.encode(cwd.as_bytes()));
                }
                if let Some(log) = &p.child_log {
                    body.push_str(":child_log=");
                    body.push_str(&BASE64_STD.encode(log.as_bytes()));
                }
                Ok(body)
            }
            Message::Clear(p) => {
                p.validate()?;
                let mut body = String::from("op=clear");
                if let Some(app) = &p.app {
                    body.push_str(":app=");
                    body.push_str(app);
                }
                if let Some(id) = &p.id {
                    body.push_str(":id=");
                    body.push_str(id);
                }
                Ok(body)
            }
        }
    }

    /// Encodes a complete `OSC 7601` sequence terminated with `ESC \`.
    pub fn encode(&self) -> Result<String, Osc7601Error> {
        let body = self.encode_body()?;
        let seq = format!("{OSC_PREFIX}{body}{ST}");
        if seq.len() > MAX_SEQUENCE_BYTES {
            return Err(Osc7601Error::SequenceTooLong(seq.len()));
        }
        Ok(seq)
    }

    /// Parses a complete `OSC 7601` sequence (accepting either `ESC \` or `BEL`).
    pub fn parse(seq: &str) -> Result<Self, Osc7601Error> {
        if seq.len() > MAX_SEQUENCE_BYTES {
            return Err(Osc7601Error::SequenceTooLong(seq.len()));
        }
        let rest = seq
            .strip_prefix(OSC_PREFIX)
            .ok_or(Osc7601Error::InvalidEnvelope("missing ESC ] 7601 ; prefix"))?;
        let body = rest
            .strip_suffix(ST)
            .or_else(|| rest.strip_suffix('\x07'))
            .ok_or(Osc7601Error::InvalidEnvelope(
                "missing ST or BEL terminator",
            ))?;
        Self::parse_body(body)
    }

    /// Parses an `OSC 7601` body (`?` or `key=value[:key=value...]`).
    pub fn parse_body(body: &str) -> Result<Self, Osc7601Error> {
        if body == "?" {
            return Ok(Message::Query);
        }
        if body.is_empty() {
            return Err(Osc7601Error::MissingKey("op"));
        }

        let mut seen = HashSet::new();
        let mut op: Option<&str> = None;
        let mut app: Option<&str> = None;
        let mut id: Option<&str> = None;
        let mut host: Option<&str> = None;
        let mut machine: Option<&str> = None;
        let mut cwd: Option<&str> = None;
        let mut log: Option<&str> = None;
        let mut parent_app: Option<&str> = None;
        let mut parent_id: Option<&str> = None;
        let mut rel: Option<&str> = None;
        let mut parent_at: Option<&str> = None;
        let mut parent_host: Option<&str> = None;
        let mut parent_machine: Option<&str> = None;
        let mut parent_cwd: Option<&str> = None;
        let mut parent_log: Option<&str> = None;
        let mut child_app: Option<&str> = None;
        let mut child_id: Option<&str> = None;
        let mut at: Option<&str> = None;
        let mut child_host: Option<&str> = None;
        let mut child_machine: Option<&str> = None;
        let mut child_cwd: Option<&str> = None;
        let mut child_log: Option<&str> = None;

        for pair in body.split(':') {
            let (k, v) = pair
                .split_once('=')
                .ok_or_else(|| Osc7601Error::MalformedPair(pair.to_string()))?;
            validate_key(k)?;
            if v.is_empty() {
                return Err(Osc7601Error::MalformedPair(pair.to_string()));
            }
            if v.chars().any(is_forbidden_control) {
                return Err(Osc7601Error::ForbiddenControlInValue(k.to_string()));
            }
            if !seen.insert(k) {
                return Err(Osc7601Error::DuplicateKey(k.to_string()));
            }
            match k {
                "op" => op = Some(v),
                "app" => app = Some(v),
                "id" => id = Some(v),
                "host" => host = Some(v),
                "machine" => machine = Some(v),
                "cwd" => cwd = Some(v),
                "log" => log = Some(v),
                "parent_app" => parent_app = Some(v),
                "parent_id" => parent_id = Some(v),
                "rel" => rel = Some(v),
                "parent_at" => parent_at = Some(v),
                "parent_host" => parent_host = Some(v),
                "parent_machine" => parent_machine = Some(v),
                "parent_cwd" => parent_cwd = Some(v),
                "parent_log" => parent_log = Some(v),
                "child_app" => child_app = Some(v),
                "child_id" => child_id = Some(v),
                "at" => at = Some(v),
                "child_host" => child_host = Some(v),
                "child_machine" => child_machine = Some(v),
                "child_cwd" => child_cwd = Some(v),
                "child_log" => child_log = Some(v),
                // Unknown keys and reserved OSC 7602 keys (`pid`, `time`, `mac`)
                // are safely ignored in unauthenticated OSC 7601.
                _ => {}
            }
        }

        match op.ok_or(Osc7601Error::MissingKey("op"))? {
            "set" => {
                let app = app.ok_or(Osc7601Error::MissingKey("app"))?;
                let id = id.ok_or(Osc7601Error::MissingKey("id"))?;
                let mut session = SessionRef::new(app, id);
                session.host = host.map(str::to_string);
                session.machine = machine.map(str::to_string);
                session.cwd = cwd.map(|v| decode_b64_path("cwd", v)).transpose()?;
                session.log = log.map(|v| decode_b64_path("log", v)).transpose()?;

                let any_parent = parent_app.is_some()
                    || parent_id.is_some()
                    || rel.is_some()
                    || parent_at.is_some()
                    || parent_host.is_some()
                    || parent_machine.is_some()
                    || parent_cwd.is_some()
                    || parent_log.is_some();

                let parent = if any_parent {
                    let (Some(p_app), Some(p_id), Some(p_rel)) = (parent_app, parent_id, rel)
                    else {
                        return Err(Osc7601Error::IncompleteParent);
                    };
                    let mut p_session = SessionRef::new(p_app, p_id);
                    p_session.at = parent_at.map(str::to_string);
                    p_session.host = parent_host.map(str::to_string);
                    p_session.machine = parent_machine.map(str::to_string);
                    p_session.cwd = parent_cwd
                        .map(|v| decode_b64_path("parent_cwd", v))
                        .transpose()?;
                    p_session.log = parent_log
                        .map(|v| decode_b64_path("parent_log", v))
                        .transpose()?;
                    Some(ParentRef::new(p_rel, p_session))
                } else {
                    None
                };

                let payload = SetPayload { session, parent };
                payload.validate()?;
                Ok(Message::Set(payload))
            }
            "spawn" => {
                let payload = SpawnPayload {
                    parent_app: app.ok_or(Osc7601Error::MissingKey("app"))?.to_string(),
                    parent_id: id.ok_or(Osc7601Error::MissingKey("id"))?.to_string(),
                    child_app: child_app
                        .ok_or(Osc7601Error::MissingKey("child_app"))?
                        .to_string(),
                    child_id: child_id.map(str::to_string),
                    rel: rel.ok_or(Osc7601Error::MissingKey("rel"))?.to_string(),
                    at: at.map(str::to_string),
                    child_host: child_host.map(str::to_string),
                    child_machine: child_machine.map(str::to_string),
                    child_cwd: child_cwd
                        .map(|v| decode_b64_path("child_cwd", v))
                        .transpose()?,
                    child_log: child_log
                        .map(|v| decode_b64_path("child_log", v))
                        .transpose()?,
                };
                payload.validate()?;
                Ok(Message::Spawn(payload))
            }
            "clear" => {
                let payload = ClearPayload {
                    app: app.map(str::to_string),
                    id: id.map(str::to_string),
                };
                payload.validate()?;
                Ok(Message::Clear(payload))
            }
            other => Err(Osc7601Error::UnknownOp(other.to_string())),
        }
    }
}

fn decode_b64_path(field: &'static str, encoded: &str) -> Result<String, Osc7601Error> {
    let bytes = BASE64_STD
        .decode(encoded.as_bytes())
        .map_err(|_| Osc7601Error::InvalidBase64(field))?;
    let s = String::from_utf8(bytes).map_err(|_| Osc7601Error::InvalidUtf8(field))?;
    validate_path(field, &s)?;
    Ok(s)
}

/// Stateful `OSC 7601` emitter with deduplication for `op=set`.
#[derive(Debug, Clone)]
pub struct LineageEmitter {
    enabled: bool,
    last_set: Option<SetPayload>,
}

impl LineageEmitter {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            last_set: None,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Emits `op=set` if enabled and changed since the last `op=set`.
    pub fn emit_set<W: Write + ?Sized>(
        &mut self,
        payload: &SetPayload,
        out: &mut W,
    ) -> Result<bool, EmitIoError> {
        if !self.enabled {
            return Ok(false);
        }
        if self.last_set.as_ref() == Some(payload) {
            return Ok(false);
        }
        let wire = Message::Set(payload.clone()).encode()?;
        out.write_all(wire.as_bytes())?;
        self.last_set = Some(payload.clone());
        Ok(true)
    }

    /// Emits a transient `op=spawn` announcement if enabled.
    pub fn emit_spawn<W: Write + ?Sized>(
        &self,
        payload: &SpawnPayload,
        out: &mut W,
    ) -> Result<bool, EmitIoError> {
        if !self.enabled {
            return Ok(false);
        }
        let wire = Message::Spawn(payload.clone()).encode()?;
        out.write_all(wire.as_bytes())?;
        Ok(true)
    }

    /// Emits `op=clear` and resets deduplication state if enabled.
    pub fn emit_clear<W: Write + ?Sized>(
        &mut self,
        payload: &ClearPayload,
        out: &mut W,
    ) -> Result<bool, EmitIoError> {
        if !self.enabled {
            return Ok(false);
        }
        let wire = Message::Clear(payload.clone()).encode()?;
        out.write_all(wire.as_bytes())?;
        self.last_set = None;
        Ok(true)
    }
}

/// Combined encoding + I/O error returned by [`LineageEmitter`].
#[derive(Debug)]
pub enum EmitIoError {
    Encode(Osc7601Error),
    Io(io::Error),
}

impl From<Osc7601Error> for EmitIoError {
    fn from(e: Osc7601Error) -> Self {
        EmitIoError::Encode(e)
    }
}

impl From<io::Error> for EmitIoError {
    fn from(e: io::Error) -> Self {
        EmitIoError::Io(e)
    }
}

impl fmt::Display for EmitIoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EmitIoError::Encode(e) => write!(f, "{e}"),
            EmitIoError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for EmitIoError {}
