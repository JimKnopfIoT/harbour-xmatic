#!/bin/sh
# Names the state of everything the checks look at. Asked by scripts/check.sh and
# by the .pro; translations stay out, the build itself rewrites them.
cd "$(dirname "$0")/.." || exit 1
find src qml tests core/src core/vendor core/Cargo.toml core/Cargo.lock core/.cargo \
     scripts/check.sh harbour-xmatic.pro ./*.desktop \
     -name generated -prune -o -name __pycache__ -prune -o -type f -print 2>/dev/null \
    | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -c1-16
