#!/usr/bin/env bash
# cross-build-darling.sh - cross-compile our fork of Darling (the commit that the submodule `darling` pins) for x86_64
# Debian 13 inside an arm64 Debian 13 container (Docker/OrbStack). Output: <out>/darling-<sha12>-x86_64-debian13.tar.zst
set -Eeuo pipefail

IMAGE="sugarplum/cross-build:debian13"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(dirname "$SCRIPT_DIR")"

COMMIT=""
JOBS=""
OUT="$REPO_DIR/dist"
MODE="full"
TARGETS=""
SHELL_MODE=0
REBUILD_IMAGE=0
CLEAN_BUILD=0

log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die() { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }
trap 'printf "ERROR: command failed (exit %s) at line %s: %s\n" "$?" "$LINENO" "$BASH_COMMAND" >&2' ERR

usage() {
  cat <<USAGE
Usage: ${0##*/} [options]

Cross-compile Darling (x86_64 Linux) in a native arm64 Debian 13 container and
produce a tarball for scripts/bootstrap-debian13.sh --from-tarball.

  --darling-commit SHA  another commit of our fork (default: the pin of the submodule darling)
  --jobs N              Parallel jobs (default: Docker's NCPU)
  --out DIR             Output directory (default: <repo>/dist)
  --sync-only           Clone or update the sources only; no configure or build
  --configure-only      Update the sources and configure only
  --targets "a b c"     Partial build of these CMake targets; no packaging
  --shell               Interactive shell in the container (volumes mounted)
  --rebuild-image       Rebuild the image even if it exists
  --clean-build         Remove the build volume (aqua4darling-build) and exit
  -h, --help            Show this help

Source, build and ccache live in named Docker volumes (aqua4darling-src,
aqua4darling-build, aqua4darling-ccache), not in macOS bind mounts.
USAGE
}

need_arg() { [[ $# -ge 2 && -n "${2:-}" ]] || die "option $1 needs a value"; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --darling-commit) need_arg "$@"; COMMIT="$2"; shift 2 ;;
    --jobs)           need_arg "$@"; JOBS="$2"; shift 2 ;;
    --out)            need_arg "$@"; OUT="$2"; shift 2 ;;
    --sync-only)      MODE="sync"; shift ;;
    --configure-only) MODE="configure"; shift ;;
    --targets)        need_arg "$@"; TARGETS="$2"; MODE="targets"; shift 2 ;;
    --shell)          SHELL_MODE=1; shift ;;
    --rebuild-image)  REBUILD_IMAGE=1; shift ;;
    --clean-build)    CLEAN_BUILD=1; shift ;;
    -h|--help)        usage; exit 0 ;;
    *) usage >&2; die "unknown option: $1" ;;
  esac
done

command -v docker >/dev/null 2>&1 || die "docker not found"
docker info >/dev/null 2>&1 || die "docker daemon not reachable"
if [[ -z "$COMMIT" ]]; then COMMIT="$("$SCRIPT_DIR/submodule-pin.sh" darling)"; fi
URL="$("$SCRIPT_DIR/submodule-pin.sh" darling url)"
[[ "$COMMIT" =~ ^[0-9a-fA-F]{7,40}$ ]] || die "--darling-commit must be a hex SHA"
if [[ -z "$JOBS" ]]; then JOBS="$(docker info --format '{{.NCPU}}')"; fi
[[ "$JOBS" =~ ^[1-9][0-9]*$ ]] || die "--jobs must be a positive integer"

if [[ "$CLEAN_BUILD" -eq 1 ]]; then
  log "removing build volume"
  docker volume rm aqua4darling-build >/dev/null 2>&1 || log "(volume did not exist)"
  exit 0
fi

if [[ "$REBUILD_IMAGE" -eq 1 ]] || ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
  log "building image $IMAGE"
  docker build --platform linux/arm64 -t "$IMAGE" \
    -f "$SCRIPT_DIR/container/Dockerfile.cross" "$SCRIPT_DIR/container"
fi

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

BASE_DIGEST="$(docker image inspect --format '{{if .RepoDigests}}{{index .RepoDigests 0}}{{end}}' debian:13 2>/dev/null || true)"
[[ -n "$BASE_DIGEST" ]] || BASE_DIGEST="image-id:$(docker image inspect --format '{{.Id}}' "$IMAGE")"

RUN_ARGS=(
  --rm --platform linux/arm64
  -v aqua4darling-src:/work/darling
  -v aqua4darling-build:/work/build
  -v aqua4darling-ccache:/root/.ccache
  -v "$SCRIPT_DIR:/scripts:ro"
  -v "$OUT:/out"
  -e "SUGARPLUM_CROSS_BUILD_JOBS=$JOBS" -e "SUGARPLUM_CROSS_BUILD_COMMIT=$COMMIT" -e "SUGARPLUM_CROSS_BUILD_URL=$URL" -e "SUGARPLUM_CROSS_BUILD_MODE=$MODE"
  -e "SUGARPLUM_CROSS_BUILD_TARGETS=$TARGETS" -e "SUGARPLUM_CROSS_BUILD_BASE_IMAGE_DIGEST=$BASE_DIGEST"
)

rc=0
if [[ "$SHELL_MODE" -eq 1 ]]; then
  docker run -it "${RUN_ARGS[@]}" "$IMAGE" bash || rc=$?
else
  docker run "${RUN_ARGS[@]}" "$IMAGE" bash /scripts/container/cross-build-inner.sh || rc=$?
fi

echo
log "container exit status: $rc"
log "files in $OUT:"
ls -l "$OUT" "$OUT/logs" 2>/dev/null || true
exit "$rc"
