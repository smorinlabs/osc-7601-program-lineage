default:
    @just --list

# Check Rust formatting (read-only)
[group('ci')]
format-check:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v cargo >/dev/null 2>&1 || { echo "Missing prerequisite: cargo (install Rust via rustup)" >&2; exit 1; }
    cd implementations/rust && cargo fmt --all -- --check

# Run Clippy lints across all Rust targets
[group('ci')]
lint:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v cargo >/dev/null 2>&1 || { echo "Missing prerequisite: cargo (install Rust via rustup)" >&2; exit 1; }
    cd implementations/rust && cargo clippy --all-targets -- -D warnings

# Run Rust unit and integration tests
[group('ci')]
test:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v cargo >/dev/null 2>&1 || { echo "Missing prerequisite: cargo (install Rust via rustup)" >&2; exit 1; }
    cd implementations/rust && cargo test --all-targets

# Run Rust doc tests
[group('ci')]
doc-test:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v cargo >/dev/null 2>&1 || { echo "Missing prerequisite: cargo (install Rust via rustup)" >&2; exit 1; }
    cd implementations/rust && cargo test --doc

# Run POSIX sh lineage-wrap tests
[group('ci')]
test-posix-wrapper:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v sh >/dev/null 2>&1 || { echo "Missing prerequisite: sh" >&2; exit 1; }
    sh contrib/test-lineage-wrap.sh

# Validate JSON schemas and lineage-edge test vectors
[group('ci')]
check-schemas:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v python3 >/dev/null 2>&1 || { echo "Missing prerequisite: python3" >&2; exit 1; }
    if python3 -c "import jsonschema, referencing" >/dev/null 2>&1; then
        py_cmd=(python3)
    elif command -v uv >/dev/null 2>&1; then
        py_cmd=(uv run --no-project --with jsonschema --with referencing python3)
    else
        echo "Missing prerequisite: Python packages 'jsonschema' and 'referencing' (run: pip install jsonschema referencing, or install uv: brew install uv)" >&2
        exit 1
    fi
    "${py_cmd[@]}" - <<'PY'
    import json
    from pathlib import Path
    import jsonschema
    from referencing import Registry, Resource

    root = Path(".")
    schemas = {}
    resources = []
    for p in sorted((root / "schemas").glob("*.schema.json")):
        data = json.loads(p.read_text())
        jsonschema.Draft202012Validator.check_schema(data)
        schemas[p.name] = data
        resources.append((data["$id"], Resource.from_contents(data)))
        resources.append((p.name, Resource.from_contents(data)))

    registry = Registry().with_resources(resources)
    edge_val = jsonschema.Draft202012Validator(schemas["lineage-edge.schema.json"], registry=registry)
    linked_val = jsonschema.Draft202012Validator(schemas["child-linked.schema.json"], registry=registry)
    header_val = jsonschema.Draft202012Validator(schemas["child-header.schema.json"], registry=registry)

    vec = json.loads((root / "test-vectors" / "lineage-edge.json").read_text())
    for item in vec["valid_edges"]:
        edge_val.validate(item["edge"])
    for item in vec["invalid_edges"]:
        assert list(edge_val.iter_errors(item["edge"])), f"expected invalid: {item['name']}"
    for item in vec["valid_child_linked"]:
        linked_val.validate(item)
    for item in vec["valid_child_headers"]:
        header_val.validate(item)
    print("All JSON schemas and lineage-edge test vectors validated cleanly.")
    PY

# Run local CI parity checks for the current OS (override via LOCAL_CI_OS_OVERRIDE=Linux|Darwin; pass --dry-run to preview)
[group('workflow')]
[positional-arguments]
ci-local *args:
    #!/usr/bin/env bash
    set -euo pipefail
    dry_run=0
    for arg in "$@"; do
        case "$arg" in
            --dry-run) dry_run=1 ;;
            *) echo "Unknown option for ci-local: $arg (supported: --dry-run)" >&2; exit 2 ;;
        esac
    done
    raw_os="${LOCAL_CI_OS_OVERRIDE:-$(uname -s)}"
    case "$raw_os" in
        Darwin|darwin|macOS|macos) target_os="macos" ;;
        Linux|linux)               target_os="linux" ;;
        *) echo "Unsupported OS for ci-local: ${raw_os}" >&2; exit 1 ;;
    esac

    echo "[ci-local] target_os=${target_os} (portable suite)"
    steps=(
        "just format-check"
        "just lint"
        "just test"
        "just doc-test"
        "just test-posix-wrapper"
        "just check-schemas"
    )
    for step in "${steps[@]}"; do
        echo "+ $step"
        if [ "$dry_run" -eq 0 ]; then
            eval "$step"
        fi
    done
