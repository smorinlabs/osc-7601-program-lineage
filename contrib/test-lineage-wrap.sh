#!/bin/sh
# POSIX test suite for contrib/lineage-wrap against SPEC.md and SPEC-7602.md vectors.

set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
WRAP="${SCRIPT_DIR}/lineage-wrap"
TMPDIR_TEST=$(mktemp -d)
trap 'rm -rf "$TMPDIR_TEST"' EXIT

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
expected_env=$(printf 'PROGRAM_LINEAGE_APP=borg1\nPROGRAM_LINEAGE_HOST=devbox-1\nPROGRAM_LINEAGE_ID=child-002')
assert_eq "exec_scrub_all_and_export_self" "$actual_env" "$expected_env"

# Dropbox should contain exactly one *.json file and no leftover .tmp-* files.
notify_count=$(find "$NOTIFY_DIR" -maxdepth 1 -name '*.json' | wc -l | tr -d ' ')
assert_eq "exec_notify_file_created" "$notify_count" "1"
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

printf 'All lineage-wrap tests passed.\n'
