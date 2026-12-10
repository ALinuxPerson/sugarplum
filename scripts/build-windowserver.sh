#!/usr/bin/env bash
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="aqua4darling/windowserver-build:debian13"
OUT_DIR="$ROOT/dist/windowserver"

if [[ "${1:-}" == "--rebuild-image" ]] || ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build --network=host -t "$IMAGE" -f "$ROOT/windowserver/Dockerfile.build" "$ROOT/windowserver"
fi

mkdir -p "$OUT_DIR"

docker run --rm --network=host \
    -v "$ROOT/windowserver:/src" \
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
        cargo build --release --target x86_64-unknown-linux-gnu
        cp -f /target/x86_64-unknown-linux-gnu/release/aqua-windowserver /src/.built-aqua-windowserver
        chmod +x /src/.built-aqua-windowserver
        file /src/.built-aqua-windowserver
        x86_64-linux-gnu-readelf -d /src/.built-aqua-windowserver | grep NEEDED || true
    '

mv -f "$ROOT/windowserver/.built-aqua-windowserver" "$OUT_DIR/aqua-windowserver"
ls -lh "$OUT_DIR/aqua-windowserver"
