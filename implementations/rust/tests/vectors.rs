use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use osc7601::edge::{
    ChildHeader, ChildLinked, DEFAULT_MAX_DRAIN_EDGES, LineageEdge, append_ledger_edge,
    create_private_dir, drain_notify_dir, read_ledger_edges, write_notify_edge,
};
use osc7601::env::{
    CliParentArgs, ENV_ANCESTORS, ENV_APP, ENV_ID, current_session, parse_ancestors,
    resolve_lineage, resolve_parent, scrub_and_build_child_env,
};
use osc7601::osc7601::{
    ClearPayload, LineageEmitter, Message, Osc7601Error, SetPayload, SpawnPayload,
};
use osc7601::osc7602::{
    AuthToken, AutoEmitter, DEFAULT_TIME_WINDOW_SECS, Disposition, PaneState, SignedMessage,
    verify_sequence,
};
use osc7601::{MAX_ANCESTORS_BYTES, MAX_SEQUENCE_BYTES, ParentRef, SessionRef};
use serde_json::Value;

fn vectors_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-vectors")
}

fn load_json(name: &str) -> Value {
    let path = vectors_dir().join(name);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()))
}

#[test]
fn osc7601_vectors_valid_and_invalid() {
    let doc = load_json("osc7601.json");

    for case in doc["valid"].as_array().expect("valid array") {
        let name = case["name"].as_str().unwrap();
        let wire = case["wire"].as_str().unwrap();
        let kind = case["kind"].as_str().unwrap();
        let parsed = Message::parse(wire)
            .unwrap_or_else(|e| panic!("valid case {name:?} failed to parse: {e}"));

        match kind {
            "query" => assert_eq!(parsed, Message::Query, "case {name}"),
            "set" => {
                let Message::Set(p) = &parsed else {
                    panic!("case {name}: expected Set, got {parsed:?}");
                };
                let exp_session: SessionRef =
                    serde_json::from_value(case["expected"]["session"].clone()).unwrap();
                let exp_parent: Option<ParentRef> =
                    serde_json::from_value(case["expected"]["parent"].clone()).unwrap();
                assert_eq!(p.session, exp_session, "case {name} session");
                assert_eq!(p.parent, exp_parent, "case {name} parent");
            }
            "spawn" => {
                let Message::Spawn(p) = &parsed else {
                    panic!("case {name}: expected Spawn, got {parsed:?}");
                };
                let exp = &case["expected"];
                assert_eq!(p.parent_app, exp["parent_app"].as_str().unwrap(), "{name}");
                assert_eq!(p.parent_id, exp["parent_id"].as_str().unwrap(), "{name}");
                assert_eq!(p.child_app, exp["child_app"].as_str().unwrap(), "{name}");
                assert_eq!(p.child_id.as_deref(), exp["child_id"].as_str(), "{name}");
                assert_eq!(p.rel, exp["rel"].as_str().unwrap(), "{name}");
                assert_eq!(p.at.as_deref(), exp["at"].as_str(), "{name}");
                assert_eq!(p.child_cwd.as_deref(), exp["child_cwd"].as_str(), "{name}");
            }
            "clear" => {
                let Message::Clear(p) = &parsed else {
                    panic!("case {name}: expected Clear, got {parsed:?}");
                };
                assert_eq!(p.app.as_deref(), case["expected"]["app"].as_str(), "{name}");
                assert_eq!(p.id.as_deref(), case["expected"]["id"].as_str(), "{name}");
            }
            other => panic!("unexpected vector kind {other:?}"),
        }

        if let Some(canonical) = case.get("canonical_wire").and_then(Value::as_str) {
            let reencoded = parsed
                .encode()
                .unwrap_or_else(|e| panic!("case {name} re-encode failed: {e}"));
            assert_eq!(reencoded, canonical, "canonical wire mismatch for {name}");
        }
    }

    for case in doc["invalid"].as_array().expect("invalid array") {
        let name = case["name"].as_str().unwrap();
        let wire = case["wire"].as_str().unwrap();
        assert!(
            Message::parse(wire).is_err(),
            "invalid case {name:?} unexpectedly parsed: {wire:?}"
        );
    }

    // Explicit 4096-byte boundary test.
    let pad_val = "a".repeat(MAX_SEQUENCE_BYTES);
    let oversized = format!("\x1b]7601;op=clear:extra={pad_val}\x1b\\");
    assert!(oversized.len() > MAX_SEQUENCE_BYTES);
    assert!(matches!(
        Message::parse(&oversized),
        Err(Osc7601Error::SequenceTooLong(_))
    ));
}

#[test]
fn osc7602_vectors_mac_verification_and_pane_lock() {
    let doc = load_json("osc7602.json");
    let token = AuthToken::parse(doc["token"].as_str().unwrap()).expect("valid token");
    assert_eq!(format!("{token:?}"), "AuthToken(\"[redacted]\")");

    for case in doc["valid"].as_array().expect("valid array") {
        let name = case["name"].as_str().unwrap();
        let pid = case["pid"].as_u64().unwrap() as u32;
        let time = case["time"].as_u64().unwrap();
        let body_before_mac = case["body_before_mac"].as_str().unwrap();
        let expected_mac = case["mac"].as_str().unwrap();
        let wire = case["wire"].as_str().unwrap();

        assert_eq!(
            token.compute_mac(body_before_mac),
            expected_mac,
            "MAC mismatch for {name}"
        );

        let disp = verify_sequence(wire, &token, time, DEFAULT_TIME_WINDOW_SECS, |_| None);
        let Disposition::Accepted(signed) = disp else {
            panic!("case {name} expected Accepted, got {disp:?}");
        };
        let signed = *signed;
        assert_eq!(signed.pid, pid, "{name}");
        assert_eq!(signed.time, time, "{name}");
        assert_eq!(
            signed.encode(&token).expect("re-encode"),
            wire,
            "roundtrip wire mismatch for {name}"
        );
    }

    for case in doc["invalid"].as_array().expect("invalid array") {
        let name = case["name"].as_str().unwrap();
        let now = case["now"].as_u64().unwrap();
        let wire = case["wire"].as_str().unwrap();
        let expected_disp = case["disposition"].as_str().unwrap();
        let disp = verify_sequence(wire, &token, now, DEFAULT_TIME_WINDOW_SECS, |_| None);
        match expected_disp {
            "ignored" => assert!(
                matches!(disp, Disposition::Ignored(_)),
                "case {name}: expected Ignored, got {disp:?}"
            ),
            "rejected" => assert!(
                matches!(disp, Disposition::Rejected { .. }),
                "case {name}: expected Rejected, got {disp:?}"
            ),
            other => panic!("unknown disposition {other:?}"),
        }
    }

    // Valid MAC + malformed inner 7601 body MUST be Rejected and clear owner's active record.
    let mut pane = PaneState::new(Some(token.clone()));
    let valid_set_wire = doc["valid"][0]["wire"].as_str().unwrap();
    assert!(pane.handle_7602(valid_set_wire, 1795820000));
    assert!(pane.is_verified());
    assert!(pane.active().is_some());

    let bad_inner = "pid=42100:time=1795820005:op=set:app=borg1"; // missing id
    let bad_mac = token.compute_mac(bad_inner);
    let bad_wire = format!("\x1b]7602;{bad_inner}:mac={bad_mac}\x1b\\");
    assert!(!pane.handle_7602(&bad_wire, 1795820005));
    assert!(
        pane.active().is_none(),
        "rejected 7602 must clear owner's active record"
    );
    assert!(!pane.is_verified());

    // Replay the full pane_lock_scenario from osc7602.json.
    let mut pane = PaneState::new(Some(token));
    for (idx, step) in doc["pane_lock_scenario"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let event = step["event"].as_str().unwrap();
        let wire = step["wire"].as_str().unwrap();
        let accepted = match event {
            "osc7601" => pane.handle_7601(wire),
            "osc7602" => pane.handle_7602(wire, step["now"].as_u64().unwrap()),
            other => panic!("unknown step event {other:?}"),
        };
        assert_eq!(
            accepted,
            step["expect_accepted"].as_bool().unwrap(),
            "step {idx} accepted"
        );
        assert_eq!(
            pane.is_verified(),
            step["expect_verified"].as_bool().unwrap(),
            "step {idx} verified"
        );
        assert_eq!(
            pane.active().map(|a| a.session.id.as_str()),
            step["expect_active_id"].as_str(),
            "step {idx} active_id"
        );
    }
}

#[test]
fn env_handoff_and_scrub_vectors() {
    let doc = load_json("env-handoff.json");

    for case in doc["resolution_cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let self_app = case["self_app"].as_str().unwrap();
        let env: BTreeMap<String, String> = serde_json::from_value(case["env"].clone()).unwrap();
        let cli_val = &case["cli"];
        let cli = CliParentArgs {
            parent: cli_val
                .get("parent")
                .and_then(Value::as_str)
                .map(str::to_string),
            parent_rel: cli_val
                .get("parent_rel")
                .and_then(Value::as_str)
                .map(str::to_string),
            parent_at: cli_val
                .get("parent_at")
                .and_then(Value::as_str)
                .map(str::to_string),
            parent_host: cli_val
                .get("parent_host")
                .and_then(Value::as_str)
                .map(str::to_string),
            parent_machine: cli_val
                .get("parent_machine")
                .and_then(Value::as_str)
                .map(str::to_string),
            parent_cwd: cli_val
                .get("parent_cwd")
                .and_then(Value::as_str)
                .map(str::to_string),
            parent_log: cli_val
                .get("parent_log")
                .and_then(Value::as_str)
                .map(str::to_string),
            no_parent: cli_val
                .get("no_parent")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        let expected: Option<ParentRef> = serde_json::from_value(case["expected"].clone()).unwrap();
        let self_id = case.get("self_id").and_then(Value::as_str);
        let actual = resolve_lineage(self_app, self_id, &env, &cli)
            .unwrap_or_else(|e| panic!("case {name} failed: {e}"));
        assert_eq!(actual.parent, expected, "case {name}");
        assert_eq!(
            actual.ancestors.as_deref(),
            case["expected_ancestors"].as_str(),
            "case {name} ancestors"
        );
        assert_eq!(
            actual.notify_dir.as_deref(),
            case.get("expected_notify_dir").and_then(Value::as_str),
            "case {name} notify_dir"
        );
        if self_id.is_none() {
            let parent = resolve_parent(self_app, &env, &cli).unwrap();
            assert_eq!(parent, expected, "case {name} resolve_parent");
        }
    }

    for case in doc["current_session_cases"].as_array().unwrap() {
        let env: BTreeMap<String, String> = serde_json::from_value(case["env"].clone()).unwrap();
        let expected: Vec<SessionRef> = serde_json::from_value(case["expected"].clone()).unwrap();
        assert_eq!(current_session(&env), expected, "case {}", case["name"]);
    }

    for case in doc["scrub_cases"].as_array().unwrap() {
        let inherited: BTreeMap<String, String> =
            serde_json::from_value(case["inherited_env"].clone()).unwrap();
        let child_self: SessionRef = serde_json::from_value(case["child_self"].clone()).unwrap();
        let expected: BTreeMap<String, String> =
            serde_json::from_value(case["expected_env"].clone()).unwrap();
        let actual = scrub_and_build_child_env(
            &inherited,
            &child_self,
            case["child_ancestors"].as_str(),
            case["child_notify_dir"].as_str(),
        )
        .unwrap();
        assert_eq!(actual, expected, "case {}", case["name"]);
    }
}

#[test]
fn ancestor_list_drops_the_outermost_sessions_when_too_long() {
    let entry = |n: usize| format!("codex:{n:0>120}");
    let inherited = (0..32).map(entry).collect::<Vec<_>>().join(",");
    assert!(inherited.len() <= MAX_ANCESTORS_BYTES);
    let env = BTreeMap::from([
        (ENV_ANCESTORS.to_string(), inherited),
        (ENV_APP.to_string(), "claude-code".to_string()),
        (ENV_ID.to_string(), "c".repeat(128)),
    ]);

    let list = resolve_lineage("borg1", None, &env, &CliParentArgs::default())
        .unwrap()
        .ancestors
        .unwrap();

    assert!(list.len() <= MAX_ANCESTORS_BYTES);
    assert!(list.starts_with(&entry(1)), "only the outermost is dropped");
    assert!(list.ends_with(&"c".repeat(128)), "the parent is kept");
    assert!(parse_ancestors(&list).is_some());
    let too_long = vec!["codex:x1"; 1000].join(",");
    assert!(parse_ancestors(&too_long).is_none());
}

#[test]
fn lineage_edge_vectors_dropbox_and_ledger() {
    let doc = load_json("lineage-edge.json");

    for case in doc["valid_edges"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let edge: LineageEdge = serde_json::from_value(case["edge"].clone())
            .unwrap_or_else(|e| panic!("valid edge {name} deserialize failed: {e}"));
        edge.validate()
            .unwrap_or_else(|e| panic!("valid edge {name} validate failed: {e}"));
    }

    for case in doc["invalid_edges"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let valid = serde_json::from_value::<LineageEdge>(case["edge"].clone())
            .ok()
            .and_then(|e| e.validate().ok())
            .is_some();
        assert!(!valid, "invalid edge {name} unexpectedly validated");
    }

    for item in doc["valid_child_linked"].as_array().unwrap() {
        let rec: ChildLinked = serde_json::from_value(item.clone()).unwrap();
        rec.validate().expect("valid child_linked");
    }

    for item in doc["valid_child_headers"].as_array().unwrap() {
        let hdr: ChildHeader = serde_json::from_value(item.clone()).unwrap();
        hdr.validate().expect("valid child_header");
    }

    // End-to-end dropbox security + drain + XDG ledger test.
    let tmp = tempfile::tempdir().unwrap();
    let notify_dir = tmp.path().join("notify");
    create_private_dir(&notify_dir).unwrap();

    let good_edge: LineageEdge =
        serde_json::from_value(doc["valid_edges"][1]["edge"].clone()).unwrap();
    write_notify_edge(&notify_dir, &good_edge).unwrap();

    // Mismatched parent edge should be discarded on drain.
    let wrong_parent = LineageEdge::new(
        1795820002000,
        "spawn",
        SessionRef::new("claude-code", "other-parent"),
        SessionRef::new("borg1", "child-x"),
    );
    write_notify_edge(&notify_dir, &wrong_parent).unwrap();

    // The same session under another app name is accepted.
    let renamed_parent = LineageEdge::new(
        1795820003000,
        "spawn",
        SessionRef::new("claude", "parent-001"),
        SessionRef::new("borg1", "child-y"),
    );
    write_notify_edge(&notify_dir, &renamed_parent).unwrap();

    // Dotfile (in-flight tmp) must be ignored and left untouched.
    fs::write(notify_dir.join(".tmp-inflight"), b"{}").unwrap();

    // Oversized file (>8192 B) must be ignored and unlinked.
    fs::write(notify_dir.join("oversized.json"), vec![b' '; 9000]).unwrap();

    // Symlink must be rejected and NOT read.
    #[cfg(unix)]
    {
        let outside = tmp.path().join("secret.json");
        fs::write(&outside, serde_json::to_vec(&good_edge).unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, notify_dir.join("symlink.json")).unwrap();
    }

    let drained = drain_notify_dir(&notify_dir, "parent-001", DEFAULT_MAX_DRAIN_EDGES).unwrap();
    assert_eq!(drained, vec![good_edge.clone(), renamed_parent]);
    assert!(notify_dir.join(".tmp-inflight").exists());
    assert!(!notify_dir.join("oversized.json").exists());

    // Ledger append + read roundtrip.
    let ledger = tmp.path().join("state/program-lineage/edges.jsonl");
    append_ledger_edge(&ledger, &good_edge).unwrap();
    let read_back = read_ledger_edges(&ledger).unwrap();
    assert_eq!(read_back, vec![good_edge.clone()]);

    // A line that is not UTF-8, for example cut short by a full disk, hides no other edge.
    let mut bytes = std::fs::read(&ledger).unwrap();
    let mut bad_line = serde_json::to_vec(&good_edge).unwrap();
    bad_line.pop();
    bad_line.extend_from_slice(b",\"unknown\":\"\xff\"}\n\n");
    bytes.extend_from_slice(&bad_line);
    std::fs::write(&ledger, bytes).unwrap();
    append_ledger_edge(&ledger, &good_edge).unwrap();
    let read_back = read_ledger_edges(&ledger).unwrap();
    assert_eq!(read_back, vec![good_edge.clone(), good_edge.clone()]);

    // Convert edge to parent ChildLinked record.
    let linked = good_edge.to_child_linked(Some("call_01".to_string()));
    linked.validate().unwrap();
    assert_eq!(linked.parent_at.as_deref(), Some("msg_42"));
    assert_eq!(linked.child.app, "borg1");
}

#[test]
fn emitters_dedup_and_auto_upgrade() {
    let payload = SetPayload::new(SessionRef::new("borg1", "s1"));
    let mut out = Vec::new();
    let mut em = LineageEmitter::new(true);
    assert!(em.emit_set(&payload, &mut out).unwrap());
    assert!(!em.emit_set(&payload, &mut out).unwrap()); // deduplicated
    assert!(
        em.emit_spawn(
            &SpawnPayload::new("borg1", "s1", "claude-code", "spinoff").with_child_id("s2"),
            &mut out
        )
        .unwrap()
    );
    assert!(em.emit_clear(&ClearPayload::empty(), &mut out).unwrap());
    let wire = String::from_utf8(out).unwrap();
    assert!(wire.contains("\x1b]7601;op=set:app=borg1:id=s1\x1b\\"));
    assert!(wire.contains(
        "\x1b]7601;op=spawn:app=borg1:id=s1:child_app=claude-code:child_id=s2:rel=spinoff\x1b\\"
    ));
    assert!(wire.ends_with("\x1b]7601;op=clear\x1b\\"));

    // AutoEmitter upgrades to 7602 when token present, falls back to 7601 when None.
    let token = AuthToken::parse("test-token-0123456789abcdef").unwrap();
    let mut out_7602 = Vec::new();
    let mut auto_auth = AutoEmitter::new(true, Some(token.clone()), 42100);
    auto_auth.emit_set(&payload, &mut out_7602).unwrap();
    let wire_7602 = String::from_utf8(out_7602).unwrap();
    assert!(wire_7602.starts_with("\x1b]7602;pid=42100:time="));
    assert!(wire_7602.contains(":mac="));

    let mut out_7601 = Vec::new();
    let mut auto_plain = AutoEmitter::new(true, None, 42100);
    auto_plain.emit_set(&payload, &mut out_7601).unwrap();
    assert_eq!(
        String::from_utf8(out_7601).unwrap(),
        "\x1b]7601;op=set:app=borg1:id=s1\x1b\\"
    );

    // SignedMessage rejects Query.
    assert!(
        SignedMessage::new(1, 1, Message::Query)
            .encode(&token)
            .is_err()
    );
}
