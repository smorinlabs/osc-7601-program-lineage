//! **OSC 7602** (*Authenticated Program Lineage Protocol*, rev 0.1) companion
//! encoder, constant-time SHA-256 verifier, automatic `7602 -> 7601` emitter,
//! and terminal-side pane lock-on-verify state machine.

use std::fmt;
use std::io::{self, Write};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::MAX_SEQUENCE_BYTES;
use crate::osc7601::{self, ClearPayload, Message, Osc7601Error, ST, SetPayload, SpawnPayload};

/// Environment variable supplied by `OSC 7602`-capable terminals.
pub const TOKEN_ENV_VAR: &str = "OSC7602_TOKEN";
/// OSC 7602 sequence prefix (`ESC ] 7602 ;`).
pub const OSC_PREFIX: &str = "\x1b]7602;";
/// Spec minimum token length (22 chars = 128 bits over `[A-Za-z0-9_-]`).
pub const MIN_TOKEN_LEN: usize = 22;
/// Spec maximum token length.
pub const MAX_TOKEN_LEN: usize = 64;
/// Default freshness window around current Unix epoch time (seconds).
pub const DEFAULT_TIME_WINDOW_SECS: u64 = 60;

/// Per-pane authentication secret read from [`TOKEN_ENV_VAR`].
///
/// [`Debug`] intentionally redacts the underlying value so the secret cannot
/// leak into logs or panic messages.
#[derive(Clone, PartialEq, Eq)]
pub struct AuthToken(String);

impl fmt::Debug for AuthToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthToken(\"[redacted]\")")
    }
}

impl AuthToken {
    /// Validates a raw token string against the spec grammar: `22..=64` ASCII
    /// characters in `[A-Za-z0-9_-]`.
    pub fn parse(raw: &str) -> Option<Self> {
        if !(MIN_TOKEN_LEN..=MAX_TOKEN_LEN).contains(&raw.len()) {
            return None;
        }
        if !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return None;
        }
        Some(AuthToken(raw.to_string()))
    }

    /// Reads [`TOKEN_ENV_VAR`] from the process environment, removes it so
    /// child processes cannot inherit it, and returns the validated token if
    /// present and well-formed.
    ///
    /// # Safety
    /// Calls [`std::env::remove_var`], which must only be called while the
    /// process is single-threaded (e.g. at the start of `main()` before
    /// spawning worker threads or an async runtime).
    pub unsafe fn take_from_env() -> Option<Self> {
        let raw = std::env::var(TOKEN_ENV_VAR).ok();
        // SAFETY: Caller upholds the single-threaded startup invariant.
        unsafe {
            std::env::remove_var(TOKEN_ENV_VAR);
        }
        raw.as_deref().and_then(Self::parse)
    }

    /// Computes lowercase 64-hex `sha256("<body_before_mac>:<token>")`.
    pub fn compute_mac(&self, body_before_mac: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(body_before_mac.as_bytes());
        hasher.update(b":");
        hasher.update(self.0.as_bytes());
        hex_lower(&hasher.finalize())
    }

    /// Verifies `mac_hex` against `body_before_mac` in constant time.
    pub fn verify_mac(&self, body_before_mac: &str, mac_hex: &str) -> bool {
        if mac_hex.len() != 64 {
            return false;
        }
        let expected = self.compute_mac(body_before_mac);
        constant_time_eq(expected.as_bytes(), mac_hex.as_bytes())
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

/// Errors returned while encoding an `OSC 7602` report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Osc7602Error {
    InvalidPid,
    InvalidTime,
    QueryNotAllowed,
    Inner(Osc7601Error),
    SequenceTooLong(usize),
}

impl From<Osc7601Error> for Osc7602Error {
    fn from(e: Osc7601Error) -> Self {
        Osc7602Error::Inner(e)
    }
}

impl fmt::Display for Osc7602Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Osc7602Error::InvalidPid => write!(f, "OSC 7602 pid must be non-zero"),
            Osc7602Error::InvalidTime => write!(f, "OSC 7602 time must be non-zero"),
            Osc7602Error::QueryNotAllowed => {
                write!(f, "OSC 7602 does not support feature query '?'")
            }
            Osc7602Error::Inner(e) => write!(f, "OSC 7602 inner payload error: {e}"),
            Osc7602Error::SequenceTooLong(len) => write!(
                f,
                "OSC 7602 sequence length {len} exceeds maximum {MAX_SEQUENCE_BYTES}"
            ),
        }
    }
}

impl std::error::Error for Osc7602Error {}

/// An authenticated `OSC 7602` report wrapping any non-query `OSC 7601` [`Message`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedMessage {
    pub pid: u32,
    pub time: u64,
    pub message: Message,
}

impl SignedMessage {
    pub fn new(pid: u32, time: u64, message: Message) -> Self {
        Self { pid, time, message }
    }

    /// Encodes the signed `OSC 7602` sequence using `token`.
    pub fn encode(&self, token: &AuthToken) -> Result<String, Osc7602Error> {
        if self.pid == 0 {
            return Err(Osc7602Error::InvalidPid);
        }
        if self.time == 0 {
            return Err(Osc7602Error::InvalidTime);
        }
        if matches!(self.message, Message::Query) {
            return Err(Osc7602Error::QueryNotAllowed);
        }
        let inner = self.message.encode_body()?;
        let body_before_mac = format!("pid={}:time={}:{inner}", self.pid, self.time);
        let mac = token.compute_mac(&body_before_mac);
        let seq = format!("{OSC_PREFIX}{body_before_mac}:mac={mac}{ST}");
        if seq.len() > MAX_SEQUENCE_BYTES {
            return Err(Osc7602Error::SequenceTooLong(seq.len()));
        }
        Ok(seq)
    }
}

/// Reason an `OSC 7602` sequence was ignored without altering pane state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoreReason {
    InvalidEnvelope,
    MissingOrMisplacedMac,
    InvalidMac,
    InvalidPidOrTime,
    StaleOrFutureTimestamp,
    RegressiveTimestamp,
}

/// Terminal disposition for an incoming `OSC 7602` sequence (`SPEC-7602.md` §4.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    /// Authenticated, fresh, and valid inner `OSC 7601` payload.
    Accepted(Box<SignedMessage>),
    /// Failed envelope, MAC, or timestamp checks — must NOT alter pane state.
    Ignored(IgnoreReason),
    /// Authenticated and fresh, but inner payload or size limit invalid —
    /// terminal MUST clear any active record owned by `pid`.
    Rejected { pid: u32, reason: Osc7601Error },
}

/// Parses and verifies an incoming `OSC 7602` sequence against `token`,
/// current wall-clock time `now_secs`, freshness window, and optional
/// `last_accepted_time` for the same `pid`.
pub fn verify_sequence(
    seq: &str,
    token: &AuthToken,
    now_secs: u64,
    time_window_secs: u64,
    last_accepted_time_for_pid: impl FnOnce(u32) -> Option<u64>,
) -> Disposition {
    let rest = match seq.strip_prefix(OSC_PREFIX) {
        Some(r) => r,
        None => return Disposition::Ignored(IgnoreReason::InvalidEnvelope),
    };
    let full_body = match rest.strip_suffix(ST).or_else(|| rest.strip_suffix('\x07')) {
        Some(b) => b,
        None => return Disposition::Ignored(IgnoreReason::InvalidEnvelope),
    };

    // `mac` MUST be the final key.
    let (body_before_mac, mac_hex) = match full_body.rsplit_once(":mac=") {
        Some((prefix, mac)) if !mac.contains(':') => (prefix, mac),
        _ => return Disposition::Ignored(IgnoreReason::MissingOrMisplacedMac),
    };

    if !token.verify_mac(body_before_mac, mac_hex) {
        return Disposition::Ignored(IgnoreReason::InvalidMac);
    }

    // Parse leading `pid=<u32>:time=<u64>:<inner>`.
    let mut parts = body_before_mac.splitn(3, ':');
    let pid_part = parts.next().unwrap_or("");
    let time_part = parts.next().unwrap_or("");
    let inner_body = parts.next().unwrap_or("");

    let pid = match pid_part.strip_prefix("pid=").and_then(parse_positive_u32) {
        Some(p) => p,
        None => return Disposition::Ignored(IgnoreReason::InvalidPidOrTime),
    };
    let time = match time_part.strip_prefix("time=").and_then(parse_positive_u64) {
        Some(t) => t,
        None => return Disposition::Ignored(IgnoreReason::InvalidPidOrTime),
    };

    if now_secs.abs_diff(time) > time_window_secs {
        return Disposition::Ignored(IgnoreReason::StaleOrFutureTimestamp);
    }
    if let Some(prev) = last_accepted_time_for_pid(pid)
        && time < prev
    {
        return Disposition::Ignored(IgnoreReason::RegressiveTimestamp);
    }

    // Past auth & freshness: any limit or inner validation error is REJECTED.
    if seq.len() > MAX_SEQUENCE_BYTES {
        return Disposition::Rejected {
            pid,
            reason: Osc7601Error::SequenceTooLong(seq.len()),
        };
    }

    // Inner body MUST NOT contain reserved keys `pid`, `time`, or `mac`.
    for pair in inner_body.split(':') {
        if let Some((k, _)) = pair.split_once('=')
            && matches!(k, "pid" | "time" | "mac")
        {
            return Disposition::Rejected {
                pid,
                reason: Osc7601Error::DuplicateKey(k.to_string()),
            };
        }
    }

    match Message::parse_body(inner_body) {
        Ok(Message::Query) => Disposition::Rejected {
            pid,
            reason: Osc7601Error::UnknownOp("?".to_string()),
        },
        Ok(msg) => Disposition::Accepted(Box::new(SignedMessage {
            pid,
            time,
            message: msg,
        })),
        Err(reason) => Disposition::Rejected { pid, reason },
    }
}

fn parse_positive_u32(s: &str) -> Option<u32> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().filter(|&v| v > 0)
}

fn parse_positive_u64(s: &str) -> Option<u64> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok().filter(|&v| v > 0)
}

/// Terminal-side pane state implementing the `OSC 7601` + `OSC 7602`
/// lock-on-verify state machine (`SPEC-7602.md` §4.2).
#[derive(Debug, Clone)]
pub struct PaneState {
    token: Option<AuthToken>,
    time_window_secs: u64,
    active: Option<SetPayload>,
    verified: bool,
    owner_pid: Option<u32>,
    last_accepted_time: Option<u64>,
    spawns: Vec<SpawnPayload>,
}

impl PaneState {
    /// Creates a new unlocked pane state. Pass `Some(token)` for a terminal
    /// implementing both `OSC 7601` and `OSC 7602`, or `None` for `7601`-only.
    pub fn new(token: Option<AuthToken>) -> Self {
        Self {
            token,
            time_window_secs: DEFAULT_TIME_WINDOW_SECS,
            active: None,
            verified: false,
            owner_pid: None,
            last_accepted_time: None,
            spawns: Vec::new(),
        }
    }

    pub fn active(&self) -> Option<&SetPayload> {
        self.active.as_ref()
    }

    pub fn is_verified(&self) -> bool {
        self.verified
    }

    pub fn owner_pid(&self) -> Option<u32> {
        self.owner_pid
    }

    pub fn spawns(&self) -> &[SpawnPayload] {
        &self.spawns
    }

    /// Processes an unauthenticated `OSC 7601` sequence.
    /// Returns `true` if accepted, `false` if ignored (malformed or pane locked by `OSC 7602`).
    pub fn handle_7601(&mut self, seq: &str) -> bool {
        if self.owner_pid.is_some() {
            return false;
        }
        let Ok(msg) = Message::parse(seq) else {
            return false;
        };
        match msg {
            Message::Query => true,
            Message::Set(p) => {
                self.active = Some(p);
                self.verified = false;
                true
            }
            Message::Spawn(p) => {
                self.spawns.push(p);
                true
            }
            Message::Clear(_) => {
                self.active = None;
                self.verified = false;
                true
            }
        }
    }

    /// Processes an authenticated `OSC 7602` sequence at Unix time `now_secs`.
    /// Returns `true` if accepted, `false` if ignored or rejected.
    pub fn handle_7602(&mut self, seq: &str, now_secs: u64) -> bool {
        let Some(token) = &self.token else {
            return false;
        };
        let owner = self.owner_pid;
        let last_time = self.last_accepted_time;
        let disp = verify_sequence(seq, token, now_secs, self.time_window_secs, |pid| {
            if owner == Some(pid) { last_time } else { None }
        });

        match disp {
            Disposition::Ignored(_) => false,
            Disposition::Rejected { pid, .. } => {
                if self.owner_pid == Some(pid) {
                    self.active = None;
                    self.verified = false;
                    self.owner_pid = None;
                    self.last_accepted_time = None;
                }
                false
            }
            Disposition::Accepted(signed) => {
                let signed = *signed;
                if let Some(existing_pid) = self.owner_pid
                    && existing_pid != signed.pid
                {
                    // Another live owner currently holds the pane lock.
                    return false;
                }
                match signed.message {
                    Message::Query => false,
                    Message::Set(p) => {
                        self.active = Some(p);
                        self.verified = true;
                        self.owner_pid = Some(signed.pid);
                        self.last_accepted_time = Some(signed.time);
                        true
                    }
                    Message::Spawn(p) => {
                        self.spawns.push(p);
                        self.verified = true;
                        self.owner_pid = Some(signed.pid);
                        self.last_accepted_time = Some(signed.time);
                        true
                    }
                    Message::Clear(_) => {
                        self.active = None;
                        self.verified = false;
                        self.owner_pid = None;
                        self.last_accepted_time = None;
                        true
                    }
                }
            }
        }
    }

    /// Clears live pane binding and unlocks `OSC 7602` (preserving recorded spawns).
    pub fn on_process_exit(&mut self) {
        self.active = None;
        self.verified = false;
        self.owner_pid = None;
        self.last_accepted_time = None;
    }

    /// Called on shell prompt (`OSC 133;A`) or full terminal reset (`RIS`).
    pub fn on_reset(&mut self) {
        self.on_process_exit();
    }
}

/// Program-side emitter that upgrades automatically to `OSC 7602` when
/// [`AuthToken`] is present and falls back to `OSC 7601` otherwise.
#[derive(Debug, Clone)]
pub struct AutoEmitter {
    enabled: bool,
    token: Option<AuthToken>,
    pid: u32,
    last_time: u64,
    last_set: Option<SetPayload>,
}

impl AutoEmitter {
    pub fn new(enabled: bool, token: Option<AuthToken>, pid: u32) -> Self {
        Self {
            enabled,
            token,
            pid,
            last_time: 0,
            last_set: None,
        }
    }

    fn next_time(&mut self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1)
            .max(1);
        let t = now.max(self.last_time);
        self.last_time = t;
        t
    }

    pub fn emit_set<W: Write + ?Sized>(
        &mut self,
        payload: &SetPayload,
        out: &mut W,
    ) -> Result<bool, AutoEmitError> {
        if !self.enabled || self.last_set.as_ref() == Some(payload) {
            return Ok(false);
        }
        let wire = self.encode_message(Message::Set(payload.clone()))?;
        out.write_all(wire.as_bytes())?;
        self.last_set = Some(payload.clone());
        Ok(true)
    }

    pub fn emit_spawn<W: Write + ?Sized>(
        &mut self,
        payload: &SpawnPayload,
        out: &mut W,
    ) -> Result<bool, AutoEmitError> {
        if !self.enabled {
            return Ok(false);
        }
        let wire = self.encode_message(Message::Spawn(payload.clone()))?;
        out.write_all(wire.as_bytes())?;
        Ok(true)
    }

    pub fn emit_clear<W: Write + ?Sized>(
        &mut self,
        payload: &ClearPayload,
        out: &mut W,
    ) -> Result<bool, AutoEmitError> {
        if !self.enabled {
            return Ok(false);
        }
        let wire = self.encode_message(Message::Clear(payload.clone()))?;
        out.write_all(wire.as_bytes())?;
        self.last_set = None;
        Ok(true)
    }

    fn encode_message(&mut self, msg: Message) -> Result<String, AutoEmitError> {
        if self.token.is_some() {
            let t = self.next_time();
            let token = self.token.as_ref().expect("checked is_some");
            Ok(SignedMessage::new(self.pid, t, msg).encode(token)?)
        } else {
            Ok(msg.encode()?)
        }
    }
}

/// Combined error returned by [`AutoEmitter`].
#[derive(Debug)]
pub enum AutoEmitError {
    Osc7601(osc7601::Osc7601Error),
    Osc7602(Osc7602Error),
    Io(io::Error),
}

impl From<osc7601::Osc7601Error> for AutoEmitError {
    fn from(e: osc7601::Osc7601Error) -> Self {
        AutoEmitError::Osc7601(e)
    }
}

impl From<Osc7602Error> for AutoEmitError {
    fn from(e: Osc7602Error) -> Self {
        AutoEmitError::Osc7602(e)
    }
}

impl From<io::Error> for AutoEmitError {
    fn from(e: io::Error) -> Self {
        AutoEmitError::Io(e)
    }
}

impl fmt::Display for AutoEmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AutoEmitError::Osc7601(e) => write!(f, "{e}"),
            AutoEmitError::Osc7602(e) => write!(f, "{e}"),
            AutoEmitError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for AutoEmitError {}
