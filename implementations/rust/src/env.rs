//! Process handoff: `PROGRAM_LINEAGE_*` / `PROGRAM_LINEAGE_PARENT_*` environment variables,
//! recommended CLI flag resolution, strict precedence, and scrub-all child
//! environment construction (`SPEC.md` §10).

use std::collections::BTreeMap;

use crate::{
    MAX_ANCESTORS_BYTES, ParentRef, REL_SPAWN, SessionRef, ValidationError, validate_app,
    validate_at, validate_host, validate_id, validate_machine, validate_path, validate_rel,
};

// Ambient self environment variables.
pub const ENV_APP: &str = "PROGRAM_LINEAGE_APP";
pub const ENV_ID: &str = "PROGRAM_LINEAGE_ID";
pub const ENV_HOST: &str = "PROGRAM_LINEAGE_HOST";
pub const ENV_MACHINE: &str = "PROGRAM_LINEAGE_MACHINE";
pub const ENV_CWD: &str = "PROGRAM_LINEAGE_CWD";
pub const ENV_LOG: &str = "PROGRAM_LINEAGE_LOG";
pub const ENV_AT: &str = "PROGRAM_LINEAGE_AT";
pub const ENV_NOTIFY_DIR: &str = "PROGRAM_LINEAGE_NOTIFY_DIR";
pub const ENV_ANCESTORS: &str = "PROGRAM_LINEAGE_ANCESTORS";

// Explicit launch-time parent override variables.
pub const ENV_PARENT: &str = "PROGRAM_LINEAGE_PARENT";
pub const ENV_PARENT_APP: &str = "PROGRAM_LINEAGE_PARENT_APP";
pub const ENV_PARENT_ID: &str = "PROGRAM_LINEAGE_PARENT_ID";
pub const ENV_PARENT_REL: &str = "PROGRAM_LINEAGE_PARENT_REL";
pub const ENV_PARENT_AT: &str = "PROGRAM_LINEAGE_PARENT_AT";
pub const ENV_PARENT_HOST: &str = "PROGRAM_LINEAGE_PARENT_HOST";
pub const ENV_PARENT_MACHINE: &str = "PROGRAM_LINEAGE_PARENT_MACHINE";
pub const ENV_PARENT_CWD: &str = "PROGRAM_LINEAGE_PARENT_CWD";
pub const ENV_PARENT_LOG: &str = "PROGRAM_LINEAGE_PARENT_LOG";

/// Prefix shared by every variable scrubbed before launching child processes.
pub const LINEAGE_ENV_PREFIX: &str = "PROGRAM_LINEAGE_";

/// Prefix of the explicit launch-time parent variables.
const PARENT_ENV_PREFIX: &str = "PROGRAM_LINEAGE_PARENT_";

/// `(app, variable)` for each agent that exports its own session ID (`SPEC.md` §10.7).
///
/// `AGENT_SESSION_ID` counts only when `GOOSE_TERMINAL` is `1`. [`current_session`] and
/// [`scrub_and_build_child_env`] check this.
pub const KNOWN_AGENTS: &[(&str, &str)] = &[
    ("claude-code", "CLAUDE_CODE_SESSION_ID"),
    ("codex", "CODEX_THREAD_ID"),
    ("opencode", "OPENCODE_SESSION_ID"),
    ("muse", "MUSE_SESSION_ID"),
    ("pi", "PI_SESSION_ID"),
    ("antigravity", "ANTIGRAVITY_CONVERSATION_ID"),
    ("borg1", "BORG1_SESSION_ID"),
    ("deepseek-harness", "DSH_SESSION_ID"),
    ("goose", "AGENT_SESSION_ID"),
    ("cursor", "CURSOR_CONVERSATION_ID"),
    ("github-copilot", "COPILOT_AGENT_SESSION_ID"),
    ("grok-build", "GROK_SESSION_ID"),
    ("kimi-code", "KIMI_CODE_SESSION_ID"),
    ("qwen-code", "QWEN_CODE_SESSION_ID"),
    ("hermes-agent", "HERMES_SESSION_ID"),
    ("kiro", "KIRO_SESSION_ID"),
    ("amp", "AMP_CURRENT_THREAD_ID"),
    ("droid", "FACTORY_SESSION_ID"),
];

/// Recommended CLI parent override arguments (`SPEC.md` §10.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliParentArgs {
    /// `--parent <app>:<id>` (or bare `<id>`, defaulting `app` to `self_app`).
    pub parent: Option<String>,
    /// `--parent-rel <rel>` (defaults to `"spawn"`).
    pub parent_rel: Option<String>,
    /// `--parent-at <token>`.
    pub parent_at: Option<String>,
    /// `--parent-host <host>`.
    pub parent_host: Option<String>,
    /// `--parent-machine <id>`.
    pub parent_machine: Option<String>,
    /// `--parent-cwd <path>`.
    pub parent_cwd: Option<String>,
    /// `--parent-log <path>`.
    pub parent_log: Option<String>,
    /// `--no-parent` (explicitly suppresses all env inheritance).
    pub no_parent: bool,
}

/// What a new session records about where it came from (`SPEC.md` §10.4 and §10.6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolvedLineage {
    /// The parent session, or `None` for a root session or an unknown order.
    pub parent: Option<ParentRef>,
    /// The new session's `PROGRAM_LINEAGE_ANCESTORS` value, or `None` to leave it unset.
    pub ancestors: Option<String>,
    /// The parent's dropbox, or `None` when the inherited one is unset or belongs to
    /// another session. Record the edge in the ledger then.
    pub notify_dir: Option<String>,
}

/// Resolves parent provenance using `SPEC.md` §10.4 precedence:
///
/// 1. `--no-parent` → no parent
/// 2. CLI `--parent` (+ `--parent-*`)
/// 3. `PROGRAM_LINEAGE_PARENT=none` → no parent
/// 4. Explicit `PROGRAM_LINEAGE_PARENT_APP` + `PROGRAM_LINEAGE_PARENT_ID`
///    (+ `PROGRAM_LINEAGE_PARENT_*`)
/// 5. The current session from [`current_session`] (default `rel = "spawn"`)
/// 6. None → no parent
///
/// Pass the new session's own ID as `self_id` when it is already known, so that a
/// session resumed from inside itself does not become its own parent.
pub fn resolve_lineage(
    self_app: &str,
    self_id: Option<&str>,
    env: &BTreeMap<String, String>,
    cli: &CliParentArgs,
) -> Result<ResolvedLineage, ValidationError> {
    let inherited = inherited_sessions(self_id, env);
    let mut chain = inherited.above;
    if !inherited.current.is_empty() {
        chain.push(inherited.current.clone());
    }

    let mut is_explicit = false;
    let parent = match explicit_parent(self_app, self_id, env, cli)? {
        Explicit::None => return Ok(ResolvedLineage::default()),
        Explicit::Parent(parent) => {
            is_explicit = true;
            let is_current = matches!(inherited.current.as_slice(),
                [session] if session.id == parent.session.id);
            if !is_current {
                chain = vec![vec![parent.session.clone()]];
            }
            Some(parent)
        }
        Explicit::Unset => match inherited.current.as_slice() {
            [session] => Some(ParentRef::new(REL_SPAWN, session.clone())),
            _ => None,
        },
    };

    let parent_owns_dropbox = match (&parent, &inherited.declared_id) {
        (Some(parent), Some(declared_id)) => parent.session.id == *declared_id,
        (Some(_), None) => is_explicit,
        (None, _) => false,
    };
    Ok(ResolvedLineage {
        parent,
        ancestors: encode_ancestors(&chain),
        notify_dir: get_non_empty(env, ENV_NOTIFY_DIR)
            .filter(|_| parent_owns_dropbox)
            .map(str::to_string),
    })
}

/// Shorthand for [`resolve_lineage`] when only the parent is needed.
pub fn resolve_parent(
    self_app: &str,
    env: &BTreeMap<String, String>,
    cli: &CliParentArgs,
) -> Result<Option<ParentRef>, ValidationError> {
    resolve_lineage(self_app, None, env, cli).map(|lineage| lineage.parent)
}

/// Finds the session that started the calling program (`SPEC.md` §10.5).
///
/// Returns no entries when there is none, and more than one when the order of
/// the innermost sessions is unknown. Callers must not pick one of several.
pub fn current_session(env: &BTreeMap<String, String>) -> Vec<SessionRef> {
    inherited_sessions(None, env).current
}

/// Parses `PROGRAM_LINEAGE_ANCESTORS`, outermost first (`SPEC.md` §10.6).
///
/// Each entry holds one session, or several when their order is unknown.
/// Returns `None` when any part is malformed or the value is too long.
pub fn parse_ancestors(value: &str) -> Option<Vec<Vec<SessionRef>>> {
    if value.len() > MAX_ANCESTORS_BYTES {
        return None;
    }
    let parse_session = |raw: &str| {
        let (app, id) = raw.split_once(':')?;
        (validate_app(app).is_ok() && validate_id(id).is_ok()).then(|| SessionRef::new(app, id))
    };
    value
        .split(',')
        .map(|entry| entry.split('|').map(parse_session).collect())
        .collect()
}

enum Explicit {
    /// The user or launcher asked for no parent.
    None,
    Parent(ParentRef),
    Unset,
}

/// An explicit parent that names the new session itself is ignored.
fn explicit_parent(
    self_app: &str,
    self_id: Option<&str>,
    env: &BTreeMap<String, String>,
    cli: &CliParentArgs,
) -> Result<Explicit, ValidationError> {
    if cli.no_parent {
        return Ok(Explicit::None);
    }

    if let Some(raw_parent) = cli.parent.as_deref().filter(|s| !s.is_empty()) {
        let (app, id) = match raw_parent.split_once(':') {
            Some((a, i)) => (a, i),
            None => (self_app, raw_parent),
        };
        let rel = cli
            .parent_rel
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(REL_SPAWN);
        let mut session = SessionRef::new(app, id);
        session.at = non_empty(cli.parent_at.as_deref());
        session.host = non_empty(cli.parent_host.as_deref());
        session.machine = non_empty(cli.parent_machine.as_deref());
        session.cwd = non_empty(cli.parent_cwd.as_deref());
        session.log = non_empty(cli.parent_log.as_deref());
        let parent = ParentRef::new(rel, session);
        parent.validate()?;
        if self_id != Some(id) {
            return Ok(Explicit::Parent(parent));
        }
    }

    if env.get(ENV_PARENT).is_some_and(|v| v == "none") {
        return Ok(Explicit::None);
    }

    if let Some(session) =
        session_from_env(env, PARENT_ENV_PREFIX).filter(|s| self_id != Some(s.id.as_str()))
    {
        let rel = get_valid(env, ENV_PARENT_REL, validate_rel).unwrap_or(REL_SPAWN);
        return Ok(Explicit::Parent(ParentRef::new(rel, session)));
    }

    Ok(Explicit::Unset)
}

/// The sessions visible in an inherited environment, without the new session itself.
struct InheritedSessions {
    /// The session named by `PROGRAM_LINEAGE_APP` and `PROGRAM_LINEAGE_ID`, which owns
    /// the inherited dropbox. This can be the new session itself.
    declared_id: Option<String>,
    /// The sessions above `current`, outermost first.
    above: Vec<Vec<SessionRef>>,
    /// The current session, or several when their order is unknown.
    current: Vec<SessionRef>,
}

fn inherited_sessions(self_id: Option<&str>, env: &BTreeMap<String, String>) -> InheritedSessions {
    let is_other = |session: &SessionRef| Some(session.id.as_str()) != self_id;
    let declared = session_from_env(env, LINEAGE_ENV_PREFIX);
    let declared_id = declared.as_ref().map(|session| session.id.clone());

    let mut above = Vec::new();
    if declared.is_some() {
        above = get_non_empty(env, ENV_ANCESTORS)
            .and_then(parse_ancestors)
            .unwrap_or_default();
        for group in &mut above {
            group.retain(is_other);
        }
        above.retain(|group| !group.is_empty());
    }
    let mut current: Vec<SessionRef> = declared.into_iter().filter(is_other).collect();

    // A session that follows the spec removes these variables before it starts
    // anything, so one that is still set was set further in than `declared`.
    let mut undeclared: Vec<SessionRef> = Vec::new();
    for (app, var) in KNOWN_AGENTS {
        if !names_known_agent(var, env) {
            continue;
        }
        let Some(id) = get_valid(env, var, validate_id) else {
            continue;
        };
        let session = SessionRef::new(*app, id);
        if is_other(&session)
            && Some(id) != declared_id.as_deref()
            && undeclared.iter().all(|seen| seen.id != id)
        {
            undeclared.push(session);
        }
    }
    if !undeclared.is_empty() {
        if !current.is_empty() {
            above.push(current);
        }
        current = undeclared;
    }

    InheritedSessions {
        declared_id,
        above,
        current,
    }
}

/// Goose's variable has a general name, so it is Goose's only when `GOOSE_TERMINAL` is `1`.
fn names_known_agent(var: &str, env: &BTreeMap<String, String>) -> bool {
    var != "AGENT_SESSION_ID" || env.get("GOOSE_TERMINAL").is_some_and(|v| v == "1")
}

/// Reads `<prefix>APP`, `<prefix>ID` and the optional fields. Inherited values
/// that break the grammar count as unset, so they can never stop a program.
fn session_from_env(env: &BTreeMap<String, String>, prefix: &str) -> Option<SessionRef> {
    let field = |name: &str, validate: fn(&str) -> Result<(), ValidationError>| {
        get_valid(env, &format!("{prefix}{name}"), validate).map(str::to_string)
    };
    let mut session = SessionRef::new(field("APP", validate_app)?, field("ID", validate_id)?);
    session.at = field("AT", validate_at);
    session.host = field("HOST", validate_host);
    session.machine = field("MACHINE", validate_machine);
    session.cwd = field("CWD", |v| validate_path("cwd", v));
    session.log = field("LOG", |v| validate_path("log", v));
    Some(session)
}

fn encode_ancestors(chain: &[Vec<SessionRef>]) -> Option<String> {
    let entries: Vec<String> = chain
        .iter()
        .map(|group| {
            let sessions: Vec<String> = group
                .iter()
                .map(|s| format!("{}:{}", s.app, s.id))
                .collect();
            sessions.join("|")
        })
        .collect();
    // Drop the outermost sessions first, so the closest ones always fit.
    (0..entries.len())
        .map(|skip| entries[skip..].join(","))
        .find(|list| list.len() <= MAX_ANCESTORS_BYTES)
}

/// Returns `true` if `var_name` belongs to the `PROGRAM_LINEAGE_*` namespace and
/// must be scrubbed before spawning a subprocess.
pub fn is_lineage_env_var(var_name: &str) -> bool {
    var_name.starts_with(LINEAGE_ENV_PREFIX)
}

/// Applies the `SPEC.md` §10.4 scrub-all invariant to `inherited`: removes all
/// `PROGRAM_LINEAGE_*` variables and every [`KNOWN_AGENTS`] variable that names
/// another session, then injects only `self_ref`'s fresh ambient variables (plus
/// `ancestors` from [`resolve_lineage`] and `notify_dir` when provided).
///
/// Only for programs that have their own session. Other programs pass their
/// environment on unchanged.
pub fn scrub_and_build_child_env(
    inherited: &BTreeMap<String, String>,
    self_ref: &SessionRef,
    ancestors: Option<&str>,
    notify_dir: Option<&str>,
) -> Result<BTreeMap<String, String>, ValidationError> {
    self_ref.validate()?;
    let names_other_session = |k: &str, v: &str| {
        v != self_ref.id
            && KNOWN_AGENTS.iter().any(|(_, var)| *var == k)
            && names_known_agent(k, inherited)
    };
    let mut out: BTreeMap<String, String> = inherited
        .iter()
        .filter(|(k, v)| !is_lineage_env_var(k) && !names_other_session(k, v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    out.insert(ENV_APP.to_string(), self_ref.app.clone());
    out.insert(ENV_ID.to_string(), self_ref.id.clone());
    if let Some(at) = &self_ref.at {
        out.insert(ENV_AT.to_string(), at.clone());
    }
    if let Some(host) = &self_ref.host {
        out.insert(ENV_HOST.to_string(), host.clone());
    }
    if let Some(machine) = &self_ref.machine {
        out.insert(ENV_MACHINE.to_string(), machine.clone());
    }
    if let Some(cwd) = &self_ref.cwd {
        out.insert(ENV_CWD.to_string(), cwd.clone());
    }
    if let Some(log) = &self_ref.log {
        out.insert(ENV_LOG.to_string(), log.clone());
    }
    if let Some(list) = ancestors.filter(|s| !s.is_empty()) {
        out.insert(ENV_ANCESTORS.to_string(), list.to_string());
    }
    if let Some(dir) = notify_dir.filter(|s| !s.is_empty()) {
        out.insert(ENV_NOTIFY_DIR.to_string(), dir.to_string());
    }
    Ok(out)
}

fn non_empty(s: Option<&str>) -> Option<String> {
    s.filter(|v| !v.is_empty()).map(str::to_string)
}

fn get_non_empty<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str).filter(|v| !v.is_empty())
}

fn get_valid<'a>(
    env: &'a BTreeMap<String, String>,
    key: &str,
    validate: impl Fn(&str) -> Result<(), ValidationError>,
) -> Option<&'a str> {
    get_non_empty(env, key).filter(|v| validate(v).is_ok())
}
