#!/usr/bin/env bash
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="aqua4darling/windowserver-build:debian13"
CRATE_DIR="$ROOT/crates/windowserver"
OUT_DIR="$ROOT/dist/windowserver"

# Always build: the layer cache makes an unchanged Dockerfile cheap, and Dockerfile changes are picked up.
if [[ "${1:-}" == "--rebuild-image" ]]; then
    docker build --no-cache --network=host -t "$IMAGE" -f "$CRATE_DIR/Dockerfile.build" "$CRATE_DIR"
else
    docker build --network=host -t "$IMAGE" -f "$CRATE_DIR/Dockerfile.build" "$CRATE_DIR"
fi

mkdir -p "$OUT_DIR"

docker run --rm --network=host \
    -v "$ROOT:/src:ro" \
    -v "$OUT_DIR:/out" \
    -v aqua4darling-ws-target:/target \
    -v aqua4darling-ws-cargo:/usr/local/cargo/registry \
    -w /src \
    "$IMAGE" \
    bash -c '
        set -Eeuo pipefail
        export CARGO_TARGET_DIR=/target
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
        export CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc
        export PKG_CONFIG_ALLOW_CROSS=1
        export PKG_CONFIG_LIBDIR=/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig
        cargo build --locked --package a4d-windowserver --release --target x86_64-unknown-linux-gnu
        binary=/target/x86_64-unknown-linux-gnu/release/a4d-windowserver
        file "$binary"
        x86_64-linux-gnu-readelf -d "$binary" | grep NEEDED || true
        staged=$(mktemp /out/.a4d-windowserver.XXXXXX)
        trap "rm -f -- \"\$staged\"" EXIT
        install -m 0755 "$binary" "$staged"
        mv -f "$staged" /out/a4d-windowserver
    '

ls -lh "$OUT_DIR/a4d-windowserver"
