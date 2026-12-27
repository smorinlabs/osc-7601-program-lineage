//! Process handoff: `PROGRAM_LINEAGE_*` / `PROGRAM_LINEAGE_PARENT_*` environment variables,
//! recommended CLI flag resolution, strict precedence, and scrub-all child
//! environment construction (`SPEC.md` §10).

use std::collections::BTreeMap;

use crate::{ParentRef, REL_SPAWN, SessionRef, ValidationError};

// Ambient self environment variables.
pub const ENV_APP: &str = "PROGRAM_LINEAGE_APP";
pub const ENV_ID: &str = "PROGRAM_LINEAGE_ID";
pub const ENV_HOST: &str = "PROGRAM_LINEAGE_HOST";
pub const ENV_MACHINE: &str = "PROGRAM_LINEAGE_MACHINE";
pub const ENV_CWD: &str = "PROGRAM_LINEAGE_CWD";
pub const ENV_LOG: &str = "PROGRAM_LINEAGE_LOG";
pub const ENV_AT: &str = "PROGRAM_LINEAGE_AT";
pub const ENV_NOTIFY_DIR: &str = "PROGRAM_LINEAGE_NOTIFY_DIR";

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

/// Resolves parent provenance using `SPEC.md` §10.4 precedence:
///
/// 1. `--no-parent` → `Ok(None)`
/// 2. CLI `--parent` (+ `--parent-*`)
/// 3. `PROGRAM_LINEAGE_PARENT=none` → `Ok(None)`
/// 4. Explicit `PROGRAM_LINEAGE_PARENT_APP` + `PROGRAM_LINEAGE_PARENT_ID` (+ `PROGRAM_LINEAGE_PARENT_*`)
/// 5. Ambient `PROGRAM_LINEAGE_APP` + `PROGRAM_LINEAGE_ID` (+ `PROGRAM_LINEAGE_*`, default `rel = "spawn"`)
/// 6. None → `Ok(None)`
pub fn resolve_parent(
    self_app: &str,
    env: &BTreeMap<String, String>,
    cli: &CliParentArgs,
) -> Result<Option<ParentRef>, ValidationError> {
    if cli.no_parent {
        return Ok(None);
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
        return Ok(Some(parent));
    }

    if env
        .get(ENV_PARENT)
        .is_some_and(|v| v.eq_ignore_ascii_case("none"))
    {
        return Ok(None);
    }

    if let (Some(p_app), Some(p_id)) = (
        get_non_empty(env, ENV_PARENT_APP),
        get_non_empty(env, ENV_PARENT_ID),
    ) {
        let rel = get_non_empty(env, ENV_PARENT_REL).unwrap_or(REL_SPAWN);
        let mut session = SessionRef::new(p_app, p_id);
        session.at = get_non_empty(env, ENV_PARENT_AT).map(str::to_string);
        session.host = get_non_empty(env, ENV_PARENT_HOST).map(str::to_string);
        session.machine = get_non_empty(env, ENV_PARENT_MACHINE).map(str::to_string);
        session.cwd = get_non_empty(env, ENV_PARENT_CWD).map(str::to_string);
        session.log = get_non_empty(env, ENV_PARENT_LOG).map(str::to_string);
        let parent = ParentRef::new(rel, session);
        parent.validate()?;
        return Ok(Some(parent));
    }

    if let (Some(a_app), Some(a_id)) = (get_non_empty(env, ENV_APP), get_non_empty(env, ENV_ID)) {
        let mut session = SessionRef::new(a_app, a_id);
        session.at = get_non_empty(env, ENV_AT).map(str::to_string);
        session.host = get_non_empty(env, ENV_HOST).map(str::to_string);
        session.machine = get_non_empty(env, ENV_MACHINE).map(str::to_string);
        session.cwd = get_non_empty(env, ENV_CWD).map(str::to_string);
        session.log = get_non_empty(env, ENV_LOG).map(str::to_string);
        let parent = ParentRef::new(REL_SPAWN, session);
        parent.validate()?;
        return Ok(Some(parent));
    }

    Ok(None)
}

/// Returns `true` if `var_name` belongs to the `PROGRAM_LINEAGE_*` namespace and must
/// be scrubbed before spawning a subprocess.
pub fn is_lineage_env_var(var_name: &str) -> bool {
    var_name.starts_with(LINEAGE_ENV_PREFIX)
}

/// Applies the `SPEC.md` §10.4 scrub-all invariant to `inherited`: removes all
/// `PROGRAM_LINEAGE_*` variables (including `PROGRAM_LINEAGE_PARENT*` and `PROGRAM_LINEAGE_NOTIFY_DIR`)
/// and injects only `self_ref`'s fresh ambient `PROGRAM_LINEAGE_*` variables (plus
/// `notify_dir` when provided).
pub fn scrub_and_build_child_env(
    inherited: &BTreeMap<String, String>,
    self_ref: &SessionRef,
    notify_dir: Option<&str>,
) -> Result<BTreeMap<String, String>, ValidationError> {
    self_ref.validate()?;
    let mut out: BTreeMap<String, String> = inherited
        .iter()
        .filter(|(k, _)| !is_lineage_env_var(k))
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
