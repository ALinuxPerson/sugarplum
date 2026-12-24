#!/usr/bin/env bash
# build-dyld-probe.sh - build the experimental dyld (dist/dyld-cache-probe) on the Mac.
# Runs patches/dyld/build-probe.sh --verify-pinned-cache in the cross-build container against the Darling source and
# build volumes that scripts/cross-build-darling.sh filled (aqua4darling-src, -build, -ccache). It only rebuilds the
# `system_loader` target and restores the dyld sources afterwards; it does not rebuild Darling.
# Skips when dist/dyld-cache-probe exists unless --force. Checks that the patch it generated equals
# patches/dyld/cache-probe-verified.patch. Deploy the result only into an isolated prefix, never over the stock dyld.
set -Eeuo pipefail

IMAGE="sugarplum/cross-build:debian13"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(dirname "$SCRIPT_DIR")"
OUT="$REPO_DIR/dist/dyld-cache-probe"

log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die() { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }

force=0
case ${1:-} in
  "") ;;
  --force) force=1 ;;
  -h|--help) echo "Usage: ${0##*/} [--force]  (see the header comment)"; exit 0 ;;
  *) die "unknown option: $1" ;;
esac

if [[ -s "$OUT" && "$force" -eq 0 ]]; then
  log "$OUT exists; use --force to rebuild"
  exit 0
fi

command -v docker >/dev/null 2>&1 || die "docker not found"
docker info >/dev/null 2>&1 || die "docker daemon not reachable"
docker image inspect "$IMAGE" >/dev/null 2>&1 || die "image $IMAGE is missing; run scripts/cross-build-darling.sh once"
for volume in aqua4darling-src aqua4darling-build aqua4darling-ccache; do
  docker volume inspect "$volume" >/dev/null 2>&1 \
    || die "docker volume $volume is missing; run scripts/cross-build-darling.sh first to populate it"
done

work="$(mktemp -d "$REPO_DIR/dist/.dyld-probe.XXXXXX")"
trap 'rm -rf "$work"' EXIT

log "building the dyld cache probe in $IMAGE"
# ZERO_AR_DATE: the linker puts no object file times in the output, so the same sources give the same file. Another hash would
# have sugarplum-vm-prefix.sh assemble every prefix again.
docker run --rm --platform linux/arm64 -e ZERO_AR_DATE=1 \
  -v aqua4darling-src:/work/darling \
  -v aqua4darling-build:/work/build \
  -v aqua4darling-ccache:/root/.ccache \
  -v "$REPO_DIR/patches:/patches:ro" \
  -v "$work:/out" \
  "$IMAGE" bash /patches/dyld/build-probe.sh --verify-pinned-cache

[[ -s "$work/dyld-cache-probe" ]] || die "the container produced no dyld-cache-probe"
if cmp -s "$work/cache-probe-verified.patch" "$REPO_DIR/patches/dyld/cache-probe-verified.patch"; then
  log "generated patch matches patches/dyld/cache-probe-verified.patch"
else
  log "WARNING: the generated patch differs from patches/dyld/cache-probe-verified.patch (the Darling dyld source changed?)"
  diff -u "$REPO_DIR/patches/dyld/cache-probe-verified.patch" "$work/cache-probe-verified.patch" | head -40 >&2 || true
fi
mv -f "$work/dyld-cache-probe" "$OUT"
chmod 0755 "$OUT"
log "wrote $OUT ($(wc -c <"$OUT" | tr -d ' ') bytes)"
