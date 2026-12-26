#!/usr/bin/env bash
set -Eeuo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="sugarplum/windowserver-build:debian13"
CRATE_DIR="$ROOT/crates/windowserver"
OUT_DIR="$ROOT/dist/windowserver"

# Usage: build-windowserver.sh [--rebuild-image | --check | --test]
#   --check  runs Clippy and rustdoc with warnings as errors on the compositor and
#            its crates for Linux, and writes their test binaries to dist/windowserver/tests/
#            to run on the VM. The macOS checks cannot build the compositor.
#   --test   does what --check does, then runs each test binary in a linux/amd64 container (emulated on an arm64 Mac; image
#            `sugarplum/windowserver-test:debian13` from crates/windowserver/Dockerfile.test, built once and cached), prints
#            each binary's result line and exits nonzero if any binary fails. The recordings test runs too when
#            logs/vm/bigsur/scenarios-20261221 exists. `just test-linux` runs it.

# Reuse the local base image on machines that built Darling before the rename.
if ! docker image inspect sugarplum/cross-build:debian13 >/dev/null 2>&1 &&
    docker image inspect aqua4darling/cross-build:debian13 >/dev/null 2>&1; then
    docker tag aqua4darling/cross-build:debian13 sugarplum/cross-build:debian13
fi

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
    -v aqua4darling-ws-cargo-git:/usr/local/cargo/git \
    -w /src \
    "$IMAGE" \
    bash -c '
        set -Eeuo pipefail
        export CARGO_TARGET_DIR=/target
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
        export CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc
        export PKG_CONFIG_ALLOW_CROSS=1
        export PKG_CONFIG_LIBDIR=/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig
        if [[ $1 == --check || $1 == --test ]]; then
            packages=(-p sugarplum-windowserver -p sugarplum-windowserver-base -p sugarplum-windowserver-mach -p sugarplum-keyboard -p sugarplum-skylight-protocol -p sugarplum-logging)
            cargo clippy --locked "${packages[@]}" --all-targets --target x86_64-unknown-linux-gnu -- -D warnings
            RUSTDOCFLAGS="-D warnings" cargo doc --locked "${packages[@]}" --no-deps --target x86_64-unknown-linux-gnu
            rm -rf /out/tests
            mkdir /out/tests
            cargo test --locked --no-run "${packages[@]}" --target x86_64-unknown-linux-gnu 2>&1 |
                tee /dev/stderr |
                sed -n "s/.*Executable .*(\(.*\))$/\1/p" |
                while read -r test; do
                    name=${test##*/}
                    install -m 0755 "$test" "/out/tests/${name%-*}"
                done
            exit
        fi
        # Cargo decides by mtime, so a source put back with an old mtime would leave the previous code in the binary.
        cargo clean --workspace --release --target x86_64-unknown-linux-gnu
        cargo build --locked --package sugarplum-windowserver --release --target x86_64-unknown-linux-gnu
        binary=/target/x86_64-unknown-linux-gnu/release/sugarplum-windowserver
        file "$binary"
        x86_64-linux-gnu-readelf -d "$binary" | grep NEEDED || true
        staged=$(mktemp /out/.sugarplum-windowserver.XXXXXX)
        trap "rm -f -- \"\$staged\"" EXIT
        install -m 0755 "$binary" "$staged"
        mv -f "$staged" /out/sugarplum-windowserver
    ' bash "${1:-}"

if [[ "${1:-}" == "--test" ]]; then
    TEST_IMAGE="sugarplum/windowserver-test:debian13"
    docker build --network=host --platform linux/amd64 -t "$TEST_IMAGE" -f "$CRATE_DIR/Dockerfile.test" "$CRATE_DIR"
    recordings="$ROOT/logs/vm/bigsur/scenarios-20261221"
    mounts=()
    if [[ -d "$recordings" ]]; then
        mounts=(-v "$recordings:/recordings:ro" -e SUGARPLUM_HARNESS_MIG_RECORDINGS=/recordings)
    fi
    failed=()
    for test in "$OUT_DIR"/tests/*; do
        name=${test##*/}
        output=$(docker run --rm --platform linux/amd64 "${mounts[@]}" -v "$OUT_DIR/tests:/tests:ro" -w /tmp \
            "$TEST_IMAGE" "/tests/$name" 2>&1) && status=0 || status=$?
        # `cargo test` prints one `test result:` line; a binary that did not get that far has no line, so show its last one.
        result=$(grep "^test result:" <<<"$output" | tail -1 || true)
        printf '%-32s %s\n' "$name" "${result:-no result: $(tail -1 <<<"$output")}"
        if ((status != 0)); then
            failed+=("$name")
            grep -E "^(failures:|    [a-z_:0-9]+$|---- |thread )" <<<"$output" >&2 || true
        fi
    done
    if ((${#failed[@]})); then
        echo "failed: ${failed[*]}" >&2
        exit 1
    fi
elif [[ "${1:-}" == "--check" ]]; then
    ls -lh "$OUT_DIR/tests"
else
    ls -lh "$OUT_DIR/sugarplum-windowserver"
fi
