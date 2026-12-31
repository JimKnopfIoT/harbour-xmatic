#!/bin/bash
# Every check that needs no device. Green leaves a stamp, and the .pro builds no
# release package without the stamp of exactly these sources.
#
#   scripts/check.sh             everything
#   scripts/check.sh --offline   without the advisory check; leaves no stamp
#
# An advisory that is accepted goes into core/.cargo/audit.toml with its reason.
set -u

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 1
OFFLINE=0
case "${1:-}" in
    "") ;;
    --offline) OFFLINE=1 ;;
    *) echo "usage: scripts/check.sh [--offline]" >&2; exit 2 ;;
esac

STAMP="$ROOT/core/target/check.stamp"
LOGS="$ROOT/core/target/check"
mkdir -p "$LOGS"
# Any way out before the end leaves no stamp.
rm -f "$STAMP"
DIGEST="$(sh scripts/source-digest.sh)"
FAILED=()

step() {
    local name="$1" log
    shift
    log="$LOGS/${name// /-}.log"
    if ( "$@" ) >"$log" 2>&1; then
        printf '  ok      %s\n' "$name"
    else
        printf '  FAILED  %s\n' "$name"
        tail -n 40 "$log" | sed 's/^/          /'
        FAILED+=("$name")
    fi
}

qml_platform() {
    local sysroot plugins=""
    sysroot="$(. scripts/sdk-env.sh >/dev/null 2>&1; echo "${SFOS_SYSROOT:-}")"
    for dir in "$sysroot/usr/lib64/qt5/qml" "$sysroot/usr/lib/qt5/qml"; do
        [ -n "$sysroot" ] && [ -d "$dir" ] && plugins="$dir"
    done
    [ -n "$plugins" ] || { echo "no Sailfish target found (scripts/sdk-env.sh)"; return 1; }
    python3 -B tools/qmlplatform/es5.py qml \
        && python3 -B tools/qmlplatform/check.py "$plugins" qml \
        && python3 -B tools/qmlplatform/connections.py .
}

model_tests() {
    local qmake build="$ROOT/core/target/tests-cpp"
    qmake="$(command -v qmake-qt5 || command -v qmake)" || { echo "no Qt 5 qmake"; return 1; }
    mkdir -p "$build" && cd "$build" \
        && "$qmake" "$ROOT/tests/cpp/models.pro" \
        && make -s -j"$(nproc)" \
        && LC_ALL=C.UTF-8 ./tst_models
}

echo "→ checks"
step "qml structure"   python3 -B scripts/qml-check.py qml
step "qml platform"    qml_platform
step "desktop files"   python3 -B scripts/desktop-check.py .
step "protocol"        python3 -B tests/protocol.py .
step "javascript"      node --test tests/js/composing.test.js tests/js/links.test.js \
                                   tests/js/slash.test.js tests/js/status.test.js
step "list models"     model_tests
step "rust core"       cargo test --locked --manifest-path core/Cargo.toml
if [ "$OFFLINE" = 0 ]; then
    # No answer from the advisory database is a failure, not an all-clear.
    step "advisories"  cargo audit --file core/Cargo.lock
fi

if [ ${#FAILED[@]} -gt 0 ]; then
    echo "✗ ${#FAILED[@]} failed; full output in core/target/check/"
    exit 1
fi
if [ "$OFFLINE" = 1 ]; then
    echo "✓ green, without the advisory check: no stamp, no release build"
    exit 0
fi
if [ "$(sh scripts/source-digest.sh)" != "$DIGEST" ]; then
    echo "✗ the sources changed while the checks ran — run them again" >&2
    exit 1
fi
echo "$DIGEST" > "$STAMP"
echo "✓ green, stamped $DIGEST"
