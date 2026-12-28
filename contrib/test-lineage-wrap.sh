#!/bin/sh
# POSIX test suite for contrib/lineage-wrap against SPEC.md and SPEC-7602.md vectors.

set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
WRAP="${SCRIPT_DIR}/lineage-wrap"
TMPDIR_TEST=$(mktemp -d)
trap 'rm -rf "$TMPDIR_TEST"' EXIT

# The suite may itself run inside an agent, whose session must not leak into the tests.
for _var in $(env | awk -F= '/^(PROGRAM_LINEAGE_[A-Z_]*|[A-Z0-9_]*_(SESSION|THREAD|CONVERSATION)_ID)=/ {print $1}'); do
    unset "$_var"
done

assert_eq() {
    _name=$1
    _actual=$2
    _expected=$3
    if [ "$_actual" != "$_expected" ]; then
        printf 'FAIL [%s]\n  actual:   %s\n  expected: %s\n' "$_name" "$_actual" "$_expected" >&2
        exit 1
    fi
    printf 'PASS [%s]\n' "$_name"
}

# 1. Unauthenticated OSC 7601 emit-set
actual=$(OSC7602_TOKEN="" sh "$WRAP" emit-set \
    --app borg1 --id 019a0000-0000-7000-8000-000000000002)
expected=$(printf '\033]7601;op=set:app=borg1:id=019a0000-0000-7000-8000-000000000002\033\\')
assert_eq "osc7601_set_minimal" "$actual" "$expected"

# 2. Official OSC 7602 Vector 1 (set_minimal)
actual=$(OSC7602_TOKEN="test-token-0123456789abcdef" sh "$WRAP" emit-set \
    --pid 42100 --time 1795820000 \
    --app borg1 --id 019a0000-0000-7000-8000-000000000002)
expected=$(printf '\033]7602;pid=42100:time=1795820000:op=set:app=borg1:id=019a0000-0000-7000-8000-000000000002:mac=e5466e546fbcd52e7602b16aa80cbbd64a63860051a90c2a0312cb14d7ca865b\033\\')
assert_eq "osc7602_vector1_set_minimal" "$actual" "$expected"

# 3. Official OSC 7602 Vector 2 (set_with_parent)
actual=$(OSC7602_TOKEN="test-token-0123456789abcdef" sh "$WRAP" emit-set \
    --pid 42100 --time 1795820001 \
    --app borg1 --id 019a0000-0000-7000-8000-000000000002 \
    --host devbox-1 \
    --cwd /home/alice/projects/api-wt-auth \
    --log /home/alice/.borg1/sessions/019a0000-0000-7000-8000-000000000002.jsonl \
    --parent-app claude-code --parent-id parent-001 --parent-rel spinoff --parent-at msg_42 \
    --parent-host devbox-1 \
    --parent-cwd /home/alice/projects/api \
    --parent-log /home/alice/.claude/projects/api/parent-001.jsonl)
expected=$(printf '\033]7602;pid=42100:time=1795820001:op=set:app=borg1:id=019a0000-0000-7000-8000-000000000002:host=devbox-1:cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBpLXd0LWF1dGg=:log=L2hvbWUvYWxpY2UvLmJvcmcxL3Nlc3Npb25zLzAxOWEwMDAwLTAwMDAtNzAwMC04MDAwLTAwMDAwMDAwMDAwMi5qc29ubA==:parent_app=claude-code:parent_id=parent-001:rel=spinoff:parent_at=msg_42:parent_host=devbox-1:parent_cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBp:parent_log=L2hvbWUvYWxpY2UvLmNsYXVkZS9wcm9qZWN0cy9hcGkvcGFyZW50LTAwMS5qc29ubA==:mac=399c1d533104fb90036e2dcfe8a999054862423115a5f9f716f8b76fd16ba989\033\\')
assert_eq "osc7602_vector2_set_with_parent" "$actual" "$expected"

# 4. Official OSC 7602 Vector 3 (spawn_child)
actual=$(OSC7602_TOKEN="test-token-0123456789abcdef" sh "$WRAP" emit-spawn \
    --pid 42100 --time 1795820002 \
    --app borg1 --id 019a0000-0000-7000-8000-000000000002 \
    --child-app codex --child-id 019a0000-0000-7000-8000-000000000003 \
    --rel spawn --at 43 --child-cwd /home/alice/projects/api-wt-auth)
expected=$(printf '\033]7602;pid=42100:time=1795820002:op=spawn:app=borg1:id=019a0000-0000-7000-8000-000000000002:child_app=codex:child_id=019a0000-0000-7000-8000-000000000003:rel=spawn:at=43:child_cwd=L2hvbWUvYWxpY2UvcHJvamVjdHMvYXBpLXd0LWF1dGg=:mac=bb6beb381315d89c11a0f494673d22ee99b9ad5317364d34f82aee02b65de6ca\033\\')
assert_eq "osc7602_vector3_spawn" "$actual" "$expected"

# 5. Official OSC 7602 Vector 4 (clear)
actual=$(OSC7602_TOKEN="test-token-0123456789abcdef" sh "$WRAP" emit-clear \
    --pid 42100 --time 1795820010)
expected=$(printf '\033]7602;pid=42100:time=1795820010:op=clear:mac=c20a51d8e3677b755e1b1c0e1319ff668ea00ed165442f80b05f34db75fc25d0\033\\')
assert_eq "osc7602_vector4_clear" "$actual" "$expected"

# 6. exec: scrubs inherited PROGRAM_LINEAGE_* + OSC7602_TOKEN, writes dropbox + ledger, emits set & clear
NOTIFY_DIR="${TMPDIR_TEST}/notify"
mkdir -p "$NOTIFY_DIR"
chmod 700 "$NOTIFY_DIR"
LEDGER="${TMPDIR_TEST}/state/edges.jsonl"
OSC_OUT="${TMPDIR_TEST}/osc.log"
CHILD_ENV="${TMPDIR_TEST}/child.env"

OSC7602_TOKEN="test-token-0123456789abcdef" \
PROGRAM_LINEAGE_APP="claude-code" \
PROGRAM_LINEAGE_ID="parent-001" \
PROGRAM_LINEAGE_LOG="/home/alice/.claude/parent-001.jsonl" \
PROGRAM_LINEAGE_PARENT_APP="stale-gp" \
PROGRAM_LINEAGE_NOTIFY_DIR="$NOTIFY_DIR" \
sh "$WRAP" exec \
    --app borg1 --id child-002 --host devbox-1 \
    --ledger "$LEDGER" --out "$OSC_OUT" --ts-ms 1795820005000 \
    -- sh -c "env | grep -E '^(PROGRAM_LINEAGE_[^=]*|OSC7602_TOKEN)=' | sort > '$CHILD_ENV'"

# Child must NOT inherit OSC7602_TOKEN, PROGRAM_LINEAGE_LOG, PROGRAM_LINEAGE_PARENT_APP, or PROGRAM_LINEAGE_NOTIFY_DIR.
actual_env=$(cat "$CHILD_ENV")
expected_env=$(printf 'PROGRAM_LINEAGE_ANCESTORS=claude-code:parent-001\nPROGRAM_LINEAGE_APP=borg1\nPROGRAM_LINEAGE_HOST=devbox-1\nPROGRAM_LINEAGE_ID=child-002')
assert_eq "exec_scrub_all_and_export_self" "$actual_env" "$expected_env"

# Dropbox should contain exactly one *.json file and no leftover .tmp-* files.
notify_count=$(find "$NOTIFY_DIR" -maxdepth 1 -name '*.json' | wc -l | tr -d ' ')
assert_eq "exec_notify_file_created" "$notify_count" "1"
# The new session's ID keeps names unique, even for equal process IDs in several containers.
named_count=$(find "$NOTIFY_DIR" -maxdepth 1 -name '*-child-002.json' | wc -l | tr -d ' ')
assert_eq "dropbox_name_has_child_id" "$named_count" "1"
tmp_count=$(find "$NOTIFY_DIR" -maxdepth 1 -name '.tmp-*' | wc -l | tr -d ' ')
assert_eq "exec_no_tmp_leftover" "$tmp_count" "0"

# Ledger should contain valid JSON referencing parent claude-code:parent-001 -> child borg1:child-002.
ledger_line=$(cat "$LEDGER")
case "$ledger_line" in
    *'"v":1'*'"rel":"spawn"'*'"app":"claude-code"'*'"id":"parent-001"'*'"app":"borg1"'*'"id":"child-002"'*)
        printf 'PASS [exec_ledger_edge_recorded]\n'
        ;;
    *)
        printf 'FAIL [exec_ledger_edge_recorded]: %s\n' "$ledger_line" >&2
        exit 1
        ;;
esac

# OSC output should contain authenticated 7602 set and clear sequences.
osc_content=$(cat "$OSC_OUT")
case "$osc_content" in
    *']7602;'*'op=set:app=borg1:id=child-002'*':parent_app=claude-code:parent_id=parent-001:rel=spawn'*'op=clear'*)
        printf 'PASS [exec_osc7602_emitted]\n'
        ;;
    *)
        printf 'FAIL [exec_osc7602_emitted]: %s\n' "$osc_content" >&2
        exit 1
        ;;
esac

# Runs `exec` for borg1:b1 in an environment holding only the given NAME=VALUE pairs, and
# prints the variables the command received that matter to the spec.
# T_FLAGS holds extra options, split on spaces.
exec_child_env() {
    # shellcheck disable=SC2086
    env -i PATH="$PATH" HOME="$TMPDIR_TEST" "$@" \
        sh "$WRAP" exec --app "${T_APP:-borg1}" --id "${T_ID:-b1}" --ledger "$NEST_LEDGER" --out /dev/null \
        ${T_FLAGS:-} -- sh -c "env | grep -E '^(PROGRAM_LINEAGE_|LINEAGE_|[A-Z0-9_]*_(SESSION|THREAD|CONVERSATION)_ID=|GOOSE_TERMINAL)' | sort | tr '\n' ' '"
}

# 7. exec: an inner agent that does not follow the spec is the parent; the chain is passed on.
NEST_LEDGER="${TMPDIR_TEST}/nest/edges.jsonl"
actual=$(exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_HOST=devbox-1 \
    CLAUDE_CODE_SESSION_ID=c1 CODEX_THREAD_ID=x1)
assert_eq "exec_nested_agents_ancestors" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=claude-code:c1,codex:x1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
case "$(cat "$NEST_LEDGER")" in
    *'"parent":{"app":"codex","id":"x1"}'*) printf 'PASS [exec_nested_agents_parent]\n' ;;
    *) printf 'FAIL [exec_nested_agents_parent]: %s\n' "$(cat "$NEST_LEDGER")" >&2; exit 1 ;;
esac

# 8. exec: two agents that do not follow the spec have unknown order, so no parent is guessed.
NEST_LEDGER="${TMPDIR_TEST}/unknown/edges.jsonl"
actual=$(exec_child_env CODEX_THREAD_ID=x1 OPENCODE_SESSION_ID=o1)
assert_eq "exec_unknown_order_ancestors" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=codex:x1|opencode:o1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
[ ! -e "$NEST_LEDGER" ] || { printf 'FAIL [exec_unknown_order_no_parent]\n' >&2; exit 1; }
printf 'PASS [exec_unknown_order_no_parent]\n'

# 9. exec: a session keeps its own agent variable and is never its own parent.
actual=$(T_APP=claude-code; T_ID=c1; exec_child_env CLAUDE_CODE_SESSION_ID=c1)
assert_eq "exec_own_variable_kept" "$actual" \
    "CLAUDE_CODE_SESSION_ID=c1 PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 "

# 10. exec: unrelated LINEAGE_* variables (LineageOS) survive, and revision 0.1 names are not read.
actual=$(exec_child_env LINEAGE_BUILD=oriole LINEAGE_APP=claude-code LINEAGE_ID=old)
assert_eq "exec_unrelated_lineage_variables_kept" "$actual" \
    "LINEAGE_APP=claude-code LINEAGE_BUILD=oriole LINEAGE_ID=old PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

# 11. exec: malformed inherited values are ignored instead of stopping the command.
actual=$(exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID='not valid' \
    PROGRAM_LINEAGE_PARENT_APP='bad app' PROGRAM_LINEAGE_PARENT_ID=p1)
assert_eq "exec_malformed_inherited_values_ignored" "$actual" \
    "PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
actual=$(exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_ANCESTORS='codex:x1,,bad')
assert_eq "exec_malformed_ancestors_ignored" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=claude-code:c1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

NEST_LEDGER="${TMPDIR_TEST}/locators/edges.jsonl"
exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_HOST='bad host' \
    PROGRAM_LINEAGE_CWD="$(printf '/work\nline')" PROGRAM_LINEAGE_LOG=/logs/c1.jsonl > /dev/null
case "$(cat "$NEST_LEDGER")" in
    *'"parent":{"app":"claude-code","id":"c1","log":"/logs/c1.jsonl"}'*) printf 'PASS [exec_malformed_locators_dropped]\n' ;;
    *) printf 'FAIL [exec_malformed_locators_dropped]: %s\n' "$(cat "$NEST_LEDGER")" >&2; exit 1 ;;
esac

# An explicit parent keeps the chain only when it is the current session.
actual=$(T_FLAGS="--parent-app claude-code --parent-id c1 --parent-rel handoff"
    exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_ANCESTORS=codex:x0)
assert_eq "exec_explicit_current_parent_keeps_chain" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=codex:x0,claude-code:c1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
actual=$(T_FLAGS="--parent-app codex --parent-id x9"
    exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_ANCESTORS=codex:x0)
assert_eq "exec_explicit_other_parent_starts_new_chain" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=codex:x9 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

# --no-parent wins over every other source, and a session is never its own parent.
NEST_LEDGER="${TMPDIR_TEST}/none/edges.jsonl"
actual=$(T_FLAGS="--no-parent --parent-app codex --parent-id x9" exec_child_env CODEX_THREAD_ID=x1)
assert_eq "exec_no_parent_wins" "$actual" "PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
actual=$(exec_child_env PROGRAM_LINEAGE_PARENT_APP=borg1 PROGRAM_LINEAGE_PARENT_ID=b1)
assert_eq "exec_explicit_self_parent_ignored" "$actual" "PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
[ ! -e "$NEST_LEDGER" ] || { printf 'FAIL [exec_no_parent_recorded]: %s\n' "$(cat "$NEST_LEDGER")" >&2; exit 1; }
printf 'PASS [exec_no_parent_recorded]\n'

# A chain that is too long loses its outermost sessions and keeps the parent.
_pad=$(printf '%0120d' 0)
_long="codex:first${_pad}"
_n=0
while [ "$_n" -lt 31 ]; do
    _long="${_long},codex:${_pad}"
    _n=$((_n + 1))
done
NEST_LEDGER="${TMPDIR_TEST}/long/edges.jsonl"
actual=$(exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID="c1${_pad}" PROGRAM_LINEAGE_ANCESTORS="$_long")
assert_eq "exec_long_chain_drops_outermost" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=${_long#*,},claude-code:c1${_pad} PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

# Details of a rejected declaration are not used, and one id is one session.
NEST_LEDGER="${TMPDIR_TEST}/rejected/edges.jsonl"
exec_child_env PROGRAM_LINEAGE_APP='bad app' PROGRAM_LINEAGE_ID=x1 PROGRAM_LINEAGE_HOST=devbox-1 \
    PROGRAM_LINEAGE_LOG=/logs/x1.jsonl CODEX_THREAD_ID=x1 > /dev/null
case "$(cat "$NEST_LEDGER")" in
    *'"parent":{"app":"codex","id":"x1"}'*) printf 'PASS [exec_rejected_declaration_details_unused]\n' ;;
    *) printf 'FAIL [exec_rejected_declaration_details_unused]: %s\n' "$(cat "$NEST_LEDGER")" >&2; exit 1 ;;
esac
actual=$(exec_child_env CODEX_THREAD_ID=x1 OPENCODE_SESSION_ID=x1)
assert_eq "exec_one_id_is_one_session" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=codex:x1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

# AGENT_SESSION_ID is Goose's only when GOOSE_TERMINAL=1. Otherwise it is neither read nor removed.
NEST_LEDGER="${TMPDIR_TEST}/goose/edges.jsonl"
actual=$(exec_child_env DSH_SESSION_ID=d1 GOOSE_TERMINAL=1 AGENT_SESSION_ID=20260217_5)
assert_eq "exec_deepseek_and_goose_known" "$actual" \
    "GOOSE_TERMINAL=1 PROGRAM_LINEAGE_ANCESTORS=deepseek-harness:d1|goose:20260217_5 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
for _marker in GOOSE_TERMINAL= GOOSE_TERMINAL=true; do
    actual=$(exec_child_env "$_marker" AGENT_SESSION_ID=20260217_5 CODEX_THREAD_ID=x1)
    assert_eq "exec_agent_session_id_of_no_known_agent_${_marker}" "$actual" \
        "AGENT_SESSION_ID=20260217_5 $_marker PROGRAM_LINEAGE_ANCESTORS=codex:x1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
done
actual=$(exec_child_env AGENT_SESSION_ID=20260217_5)
assert_eq "exec_agent_session_id_alone_kept" "$actual" \
    "AGENT_SESSION_ID=20260217_5 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

# The agents in the script, in the test vectors, and in the table of SPEC.md 10.7 are the same, in the same order.
known_agents=$(awk -F'|' '
    /^### 10\.7 / { on = 1; next }
    /^#/ { on = 0 }
    on && split($3, app, "`") == 3 && split($4, var, "`") >= 3 { print app[2] ":" var[2] }' "${SCRIPT_DIR}/../SPEC.md")
_env="GOOSE_TERMINAL=1" _chain="" _n=0
for _agent in $known_agents; do
    _n=$((_n + 1))
    _env="$_env ${_agent#*:}=s$_n"
    _chain="${_chain}${_chain:+|}${_agent%%:*}:s$_n"
done
NEST_LEDGER="${TMPDIR_TEST}/known/edges.jsonl"
# shellcheck disable=SC2086
actual=$(exec_child_env $_env)
assert_eq "exec_every_known_agent" "$actual" \
    "GOOSE_TERMINAL=1 PROGRAM_LINEAGE_ANCESTORS=$_chain PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
assert_eq "vectors_hold_every_known_agent" \
    "$(grep -cF "\"child_ancestors\": \"$_chain\"" "${SCRIPT_DIR}/../test-vectors/env-handoff.json")" "1"

# A session resumed directly inside itself does not take an old ancestor as a new parent.
NEST_LEDGER="${TMPDIR_TEST}/resumed/edges.jsonl"
actual=$(T_APP=claude-code; T_ID=c1
    exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_ANCESTORS=codex:x0)
assert_eq "exec_resumed_inside_itself_keeps_ancestors" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=codex:x0 PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 "
[ ! -e "$NEST_LEDGER" ] || { printf 'FAIL [exec_resumed_inside_itself_no_parent]: %s\n' "$(cat "$NEST_LEDGER")" >&2; exit 1; }
printf 'PASS [exec_resumed_inside_itself_no_parent]\n'

# The inherited dropbox is used only when it belongs to the parent, or when --notify-dir names it.
OUTER_BOX="${TMPDIR_TEST}/outer-box"
mkdir "$OUTER_BOX"
NEST_LEDGER="${TMPDIR_TEST}/routing/edges.jsonl"
box_count() { find "$OUTER_BOX" -name '*.json' | wc -l | tr -d ' '; }
exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_NOTIFY_DIR="$OUTER_BOX" CODEX_THREAD_ID=x1 > /dev/null
PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_NOTIFY_DIR="$OUTER_BOX" \
    sh "$WRAP" record-edge --app borg1 --id b1 --parent-app codex --parent-id x9 --ledger "$NEST_LEDGER"
assert_eq "dropbox_of_another_session_unused" "$(box_count):$(wc -l < "$NEST_LEDGER" | tr -d ' ')" "0:2"
exec_child_env PROGRAM_LINEAGE_PARENT_APP=claude-code PROGRAM_LINEAGE_PARENT_ID=c1 PROGRAM_LINEAGE_NOTIFY_DIR="$OUTER_BOX" > /dev/null
assert_eq "dropbox_from_launcher_used" "$(box_count)" "1"
sh "$WRAP" record-edge --app borg1 --id b1 --parent-app codex --parent-id x9 --ledger "$NEST_LEDGER" --notify-dir "$OUTER_BOX"
assert_eq "dropbox_flag_used" "$(box_count)" "2"

# An inherited unknown order is passed on, without this session.
NEST_LEDGER="${TMPDIR_TEST}/order/edges.jsonl"
actual=$(exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_ANCESTORS='codex:x1|opencode:o1|borg1:b1')
assert_eq "exec_inherited_unknown_order_passed_on" "$actual" \
    "PROGRAM_LINEAGE_ANCESTORS=codex:x1|opencode:o1,claude-code:c1 PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "

# --parent-app and --parent-id are only valid together.
for _flag in "--parent-app codex" "--parent-id x9" "--parent-id b1"; do
    # shellcheck disable=SC2086
    if sh "$WRAP" exec --app borg1 --id b1 $_flag --out /dev/null -- true 2>/dev/null; then
        printf 'FAIL [exec_rejects_lone_parent_flag]: %s\n' "$_flag" >&2
        exit 1
    fi
done
printf 'PASS [exec_rejects_lone_parent_flag]\n'

# An invalid --parent-id is a usage error, however long it is.
if sh "$WRAP" exec --app borg1 --id b1 --parent-app codex --parent-id "$(printf '%04097d' 0)" --out /dev/null -- true 2>/dev/null; then
    printf 'FAIL [exec_rejects_long_parent_id]\n' >&2
    exit 1
fi
printf 'PASS [exec_rejects_long_parent_id]\n'

# Letters outside ASCII are invalid in every locale, and only PROGRAM_LINEAGE_PARENT=none opts out.
for _locale in C C.UTF-8 en_US.UTF-8; do
    actual=$(exec_child_env LC_ALL="$_locale" PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID="$(printf '\303\2511')" 2>/dev/null)
    assert_eq "exec_rejects_accented_id_${_locale}" "$actual" "PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 "
done

# A parent path that is too long, holds a control character or is not UTF-8 is dropped, and
# the link is kept.
_n=0
for _path in "/$(printf '%01024d' 0)" "$(printf '/work/\302\205x')" "$(printf '/work/\377x')"; do
    _n=$((_n + 1))
    NEST_LEDGER="${TMPDIR_TEST}/paths/${_n}.jsonl"
    exec_child_env PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_CWD="$_path" \
        PROGRAM_LINEAGE_LOG="$(printf '/logs/\303\251.jsonl')" > /dev/null
    case "$(cat "$NEST_LEDGER")" in
        *'"parent":{"app":"claude-code","id":"c1","log":"/logs/'*) printf 'PASS [exec_invalid_path_dropped_%s]\n' "$_n" ;;
        *) printf 'FAIL [exec_invalid_path_dropped_%s]: %s\n' "$_n" "$(cut -c1-200 "$NEST_LEDGER")" >&2; exit 1 ;;
    esac
done

# 12. exec: when nothing can be recorded or emitted, the command still runs and keeps its exit
#     code. Paths below a regular file fail for every user, root included.
BLOCKER="${TMPDIR_TEST}/regular-file"
: > "$BLOCKER"
run_blocked() {
    _rc=0
    _got=$(PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_NOTIFY_DIR="$1" \
        sh "$WRAP" exec --app borg1 --id b1 --ledger "$BLOCKER/edges.jsonl" --out "$2" \
        -- sh -c 'printf ran; exit 7' 2> "${TMPDIR_TEST}/stderr") || _rc=$?
    printf '%s:%s' "$_got" "$_rc"
}
assert_eq "exec_survives_unwritable_ledger" "$(run_blocked "" /dev/null)" "ran:7"
assert_eq "exec_reports_lost_link_once" "$(cat "${TMPDIR_TEST}/stderr")" \
    "lineage-wrap: could not record the parent link; running the command anyway"
assert_eq "exec_survives_unwritable_terminal" "$(run_blocked "" "$BLOCKER/tty")" "ran:7"
assert_eq "exec_ledger_failure_is_quiet_when_dropbox_works" \
    "$(run_blocked "$NOTIFY_DIR" /dev/null)$(cat "${TMPDIR_TEST}/stderr")" "ran:7"

# When the dropbox write fails (here, because mv fails), the ledger is used without a warning.
mkdir -p "${TMPDIR_TEST}/bin"
printf '#!/bin/sh\nexit 1\n' > "${TMPDIR_TEST}/bin/mv"
chmod +x "${TMPDIR_TEST}/bin/mv"
BAD_BOX="${TMPDIR_TEST}/bad-box"
mkdir "$BAD_BOX"
PATH="${TMPDIR_TEST}/bin:$PATH" PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 PROGRAM_LINEAGE_NOTIFY_DIR="$BAD_BOX" \
    sh "$WRAP" exec --app borg1 --id b1 --ledger "${TMPDIR_TEST}/fallback.jsonl" --out /dev/null -- true 2> "${TMPDIR_TEST}/stderr"
assert_eq "exec_dropbox_failure_uses_ledger" \
    "$(wc -l < "${TMPDIR_TEST}/fallback.jsonl" | tr -d ' ')$(ls -A "$BAD_BOX")$(cat "${TMPDIR_TEST}/stderr")" "1"

# Without HOME there is no default ledger, and the command still runs.
_rc=0
actual=$(env -i PATH="$PATH" PROGRAM_LINEAGE_APP=claude-code PROGRAM_LINEAGE_ID=c1 \
    sh "$WRAP" exec --app borg1 --id b1 --out /dev/null -- sh -c 'printf ran; exit 7' 2>/dev/null) || _rc=$?
assert_eq "exec_survives_missing_home" "${actual}:${_rc}" "ran:7"

# Values that span lines or are not UTF-8 neither stop the command nor remove other variables.
for _notes in 'PROGRAM_LINEAGE_* are removed' 'PROGRAM_LINEAGE_ID or TOKEN_FILE' 'PROGRAM_LINEAGE_ID PATH' "$(printf 'caf\351')"; do
    _rc=0
    actual=$(env -i PATH="$PATH" HOME="$TMPDIR_TEST" LC_ALL=en_US.UTF-8 TOKEN_FILE=/t NOTES="$(printf 'x\n%s' "$_notes")" PROGRAM_LINEAGE_FUTURE=1 \
        sh "$WRAP" exec --app borg1 --id b1 --out /dev/null \
        -- sh -c 'printf "%s:%s" "$TOKEN_FILE" "${PROGRAM_LINEAGE_FUTURE:-removed}"; exit 7' 2>/dev/null) || _rc=$?
    assert_eq "exec_survives_unusual_environment" "${actual}:${_rc}" "/t:removed:7"
done

# The caller's own variables reach the command unchanged, whatever they are called.
_own=""
for _name in ANCESTORS APP AT CHAIN CHILD_APP CHILD_CWD CHILD_HOST CHILD_ID CHILD_LOG CHILD_MACHINE CMD \
    CWD HOST ID KNOWN_AGENTS LEDGER_PATH LOG MACHINE MAX_ANCESTORS NOTIFY_DIR NO_PARENT \
    OUT_PATH PARENT_APP PARENT_AT PARENT_CWD PARENT_HOST PARENT_ID PARENT_LOG PARENT_MACHINE \
    PARENT_REL PID_VAL REL TIME_VAL TS_MS \
    _LW_APP _LW_CALLER_PATH _LW_KNOWN_AGENTS _lw_restore _lw_rc _lw_interrupted _lw_unused; do
    _own="${_own} ${_name}=mine"
done
# shellcheck disable=SC2086 # split on purpose
actual=$(env -i PATH="$PATH" HOME="$TMPDIR_TEST" $_own sh "$WRAP" exec --app borg1 --id b1 --host h1 \
    --parent-app codex --parent-id x1 --out /dev/null -- env | grep -vE '^(_|PWD|OLDPWD|SHLVL)=' | sort)
# shellcheck disable=SC2086
expected=$(env -i PATH="$PATH" HOME="$TMPDIR_TEST" $_own PROGRAM_LINEAGE_APP=borg1 PROGRAM_LINEAGE_ID=b1 \
    PROGRAM_LINEAGE_HOST=h1 PROGRAM_LINEAGE_ANCESTORS=codex:x1 env | sort)
assert_eq "exec_keeps_caller_variables" "$actual" "$expected"

# That includes the names this script uses itself, with any value.
_tricky=$(printf 'it'"'"'s "two"\nlines \\ $HOME \351\n\n.')
# shellcheck disable=SC2016 # expanded by the inner shell
actual=$(_LW_APP="$_tricky" _lw_restore="$_tricky" sh "$WRAP" exec --app borg1 --id b1 --no-parent --out /dev/null \
    -- sh -c 'printf "%s|%s|%s" "$_LW_APP" "$_lw_restore" "$PROGRAM_LINEAGE_APP"')
assert_eq "exec_keeps_unusual_values" "$actual" "${_tricky}|${_tricky}|borg1"

# Ctrl-C while the command runs. The command sends SIGINT to the wrapper itself, which is what a
# terminal does. A shell that was started with SIGINT ignored can never receive it.
if [ "$(sh -c 'kill -INT $$; echo ignored' 2>/dev/null)" = "ignored" ]; then
    printf 'SKIP [exec_ctrl_c]: SIGINT is ignored here, so these checks cannot run\n'
else
    for _case in "handled:trap : INT; kill -INT \$PPID; exit 7:7" "stopped:kill -INT \$PPID; kill -INT \$\$; sleep 5:130"; do
        _script=${_case#*:}
        _osc="${TMPDIR_TEST}/ctrl-c-${_case%%:*}"
        _rc=0
        sh "$WRAP" exec --app borg1 --id b1 --no-parent --out "$_osc" -- sh -c "${_script%:*}" 2>/dev/null || _rc=$?
        assert_eq "exec_ctrl_c_${_case%%:*}" "${_rc}:$(grep -c 'op=clear' "$_osc")" "${_case##*:}:1"
    done
    # A shell reports 130 both for "stopped by SIGINT" and for "exit 130"; Perl can tell them apart.
    if command -v perl > /dev/null; then
        for _case in "stopped:kill -INT \$PPID; kill -INT \$\$; sleep 5:2" "own_exit_130:exit 130:0"; do
            _script=${_case#*:}
            _signal=$(perl -e 'system(@ARGV); print $? & 127' sh "$WRAP" exec --app borg1 --id b1 --no-parent \
                --out /dev/null -- sh -c "${_script%:*}" 2>/dev/null)
            assert_eq "exec_ends_like_command_${_case%%:*}" "$_signal" "${_case##*:}"
        done
    fi
fi

# Every option with a grammar is checked, and nothing is written when one is invalid.
_bad_log="${TMPDIR_TEST}/bad-options"
rejects() {
    _rc=0
    _msg=$(sh "$WRAP" "$@" --ledger "$_bad_log" --out "$_bad_log" 2>&1) || _rc=$?
    for _last in "$@"; do :; done
    assert_eq "rejects_$1_${_option}_${_last}" "${_rc}:${_msg}" "1:lineage-wrap: invalid ${_option}"
}
_long=$(printf '%0254d' 1)
while read -r _option _value; do
    [ "$_value" != LONG ] || _value=$_long
    rejects emit-set --app borg1 --id b1 --parent-app codex --parent-id x1 "$_option" "$_value"
    rejects emit-spawn --app borg1 --id b1 --child-app codex --rel spawn "$_option" "$_value"
    rejects record-edge --app borg1 --id b1 --parent-app codex --parent-id x1 "$_option" "$_value"
done << 'OPTIONS'
--host bad host
--machine a:b
--at x:op=clear
--rel Bad
--parent-rel Bad
--parent-at x:op=clear
--parent-host LONG
--parent-machine a b
--child-id x:op=clear
--child-host bad host
--child-machine a b
--pid 0
--time 12x
--ts-ms abc
--ts-ms 007
--pid 4294967296
--time 99999999999999999
--ts-ms 99999999999999999999
OPTIONS
_option=--parent-host
_rc=0
_msg=$(sh "$WRAP" exec --app borg1 --id b1 --parent-app codex --parent-id x1 --parent-host 'bad host' \
    --ledger "$_bad_log" --out "$_bad_log" -- echo ran 2>&1) || _rc=$?
assert_eq "exec_rejects_invalid_parent_host" "${_rc}:${_msg}" "1:lineage-wrap: invalid --parent-host"
[ ! -e "$_bad_log" ] || { printf 'FAIL [invalid_options_write_nothing]\n' >&2; exit 1; }
printf 'PASS [invalid_options_write_nothing]\n'

# An empty --pid means that none was given.
actual=$(OSC7602_TOKEN=aGVsbG8td29ybGQtbm9uY2Utc2VjcmV0 sh "$WRAP" emit-clear --pid "" | cut -d ';' -f 2 | cut -d : -f 1)
case "$actual" in
    pid=[1-9]*) printf 'PASS [empty_pid_uses_default]\n' ;;
    *) printf 'FAIL [empty_pid_uses_default]: %s\n' "$actual" >&2; exit 1 ;;
esac

# The script finds its own tools when they are not on the caller's PATH, and the command still
# gets that PATH.
_sh=$(command -v sh)
_edges="${TMPDIR_TEST}/no-tools.jsonl"
_rc=0
actual=$(env -i PATH=/nonexistent HOME="$TMPDIR_TEST" PROGRAM_LINEAGE_APP=codex PROGRAM_LINEAGE_ID=x1 "$_sh" "$WRAP" exec \
    --app borg1 --id b1 --cwd /w --ledger "$_edges" --out /dev/null -- "$_sh" -c 'printf %s "$PATH"; exit 7') || _rc=$?
assert_eq "exec_without_tools_on_path" "${actual}:${_rc}:$(grep -c '"id":"x1"' "$_edges")" "/nonexistent:7:1"

# A failing date after the command changes neither its exit code nor the closing sequence.
mkdir "${TMPDIR_TEST}/bad-date"
printf '#!/bin/sh\nexit 1\n' > "${TMPDIR_TEST}/bad-date/date"
chmod +x "${TMPDIR_TEST}/bad-date/date"
_rc=0
actual=$(PATH="${TMPDIR_TEST}/bad-date:$PATH" sh "$WRAP" exec --app borg1 --id b1 --no-parent --time 1700000000 -- sh -c 'exit 7') || _rc=$?
case "${_rc}:${actual}" in
    7:*op=clear*) printf 'PASS [exec_survives_failing_date]\n' ;;
    *) printf 'FAIL [exec_survives_failing_date]: %s\n' "$_rc" >&2; exit 1 ;;
esac

# 13. record-edge: recording is the whole job, so a failure is still reported.
if sh "$WRAP" record-edge --app borg1 --id b1 --parent-app claude-code --parent-id c1 --rel spawn \
    --ledger "$BLOCKER/edges.jsonl" 2>/dev/null; then
    printf 'FAIL [record_edge_reports_failure]\n' >&2
    exit 1
fi
printf 'PASS [record_edge_reports_failure]\n'

printf 'All lineage-wrap tests passed.\n'
