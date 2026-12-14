#!/usr/bin/env bash
# cross-build-inner.sh - runs inside the arm64 Debian 13 container as root.
# Cross-compiles Darling for x86_64 Linux. Driven by env:
#   SUGARPLUM_CROSS_BUILD_{JOBS,COMMIT,MODE (full|configure|targets),TARGETS,BASE_IMAGE_DIGEST}
set -Eeuo pipefail

JOBS="${SUGARPLUM_CROSS_BUILD_JOBS:-$(nproc)}"
COMMIT="${SUGARPLUM_CROSS_BUILD_COMMIT:?COMMIT is required}"
MODE="${SUGARPLUM_CROSS_BUILD_MODE:-full}"
TARGETS="${SUGARPLUM_CROSS_BUILD_TARGETS:-}"
BASE_IMAGE_DIGEST="${SUGARPLUM_CROSS_BUILD_BASE_IMAGE_DIGEST:-unknown}"

SRC=/work/darling
PATCHDIR=/patches/darling
BUILD=/work/build
STAGE=/work/stage
OUT=/out
URL="https://github.com/darlinghq/darling.git"
TS="$(date +%Y%m%d-%H%M%S)"

mkdir -p "$OUT/logs"
LOG="$OUT/logs/cross-build-$TS.log"
exec > >(tee -a "$LOG") 2>&1

START_EPOCH="$(date +%s)"
START_HUMAN="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

log()  { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die()  { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }
trap 'printf "ERROR: command failed (exit %s) at line %s: %s\n" "$?" "$LINENO" "$BASH_COMMAND" >&2' ERR

# Keep host (arm64) libraries out of target link lines.
export PKG_CONFIG_LIBDIR=/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig
export GIT_CLONE_PROTECTION_ACTIVE=false
export CCACHE_DIR=/root/.ccache

# shellcheck source-path=SCRIPTDIR
# shellcheck source=../lib/darling-patches.sh
source /scripts/lib/darling-patches.sh

step_time() { # step_time NAME START_EPOCH
  log "TIME $1: $(( $(date +%s) - $2 ))s"
}

sync_sources() {
  local t0
  t0="$(date +%s)"
  # LFS transfers from GitHub occasionally stall at 0 bytes; make them time out and retry.
  git config --global lfs.activitytimeout 60
  git config --global lfs.dialtimeout 30
  git config --global lfs.transfer.maxretries 8
  if [[ ! -d "$SRC/.git" ]]; then
    log "cloning Darling"
    git lfs install --skip-repo
    git clone --recursive "$URL" "$SRC"
  else
    log "fetching"
    git -C "$SRC" fetch origin
  fi
  git -C "$SRC" checkout -f "$COMMIT"
  darling_reset_tree "$SRC"
  git -C "$SRC" lfs install --local
  git -C "$SRC" lfs pull
  darling_apply_patches "$SRC" "$PATCHDIR"
  [[ "$(git -C "$SRC" rev-parse HEAD)" == "$COMMIT"* || "$COMMIT" == "$(git -C "$SRC" rev-parse HEAD)"* ]] \
    || die "HEAD does not match requested commit"
  step_time "sources" "$t0"
}

configure() {
  local t0
  t0="$(date +%s)"
  mkdir -p "$BUILD"
  cd "$BUILD"
  log "configuring (log of cmake follows)"
  cmake "$SRC" \
    -DCMAKE_SYSTEM_PROCESSOR=x86_64 \
    -DCMAKE_C_COMPILER=x86_64-darling-clang -DCMAKE_CXX_COMPILER=x86_64-darling-clang++ \
    -DCMAKE_C_COMPILER_TARGET=x86_64-linux-gnu \
    -DCMAKE_CXX_COMPILER_TARGET=x86_64-linux-gnu \
    -DCMAKE_ASM_COMPILER_TARGET=x86_64-linux-gnu \
    -DDARLING_ARCHS=x86_64 \
    -DCMAKE_ASM-ATT_COMPILER=x86_64-linux-gnu-as \
    -DHOST_CC=clang -DHOST_CXX=clang++ \
    -DCMAKE_INSTALL_PREFIX=/usr/local
  step_time "configure" "$t0"

  log "CMakeCache assertions"
  local v
  for v in CMAKE_SYSTEM_PROCESSOR DARLING_ARCHS DARLING_CROSS_BUILD CMAKE_INSTALL_PREFIX CMAKE_C_COMPILER_TARGET; do
    grep -E "^${v}[:=]" "$BUILD/CMakeCache.txt" || echo "(not in cache) $v"
  done
  grep -qE '^CMAKE_SYSTEM_PROCESSOR(:[A-Z]+)?=x86_64$' "$BUILD/CMakeCache.txt" || die "CMAKE_SYSTEM_PROCESSOR is not x86_64"
  grep -qE '^DARLING_ARCHS(:[A-Z]+)?=x86_64$' "$BUILD/CMakeCache.txt" || die "DARLING_ARCHS is not x86_64"
  grep -qE '^DARLING_CROSS_BUILD(:[A-Z]+)?=ON$' "$BUILD/CMakeCache.txt" || die "DARLING_CROSS_BUILD is not ON"
}

build() {
  local t0
  t0="$(date +%s)"
  cd "$BUILD"
  if [[ -n "$TARGETS" ]]; then
    log "building targets: $TARGETS"
    # shellcheck disable=SC2086  # intentional word splitting of the target list
    cmake --build "$BUILD" -j"$JOBS" --target $TARGETS
  else
    log "building everything"
    cmake --build "$BUILD" -j"$JOBS"
  fi
  step_time "build" "$t0"
}

package() {
  local t0 sha12 base elf_lines="" f p bad=0
  t0="$(date +%s)"
  sha12="$(git -C "$SRC" rev-parse HEAD | cut -c1-12)"
  base="darling-$sha12-x86_64-debian13"

  log "staging install"
  rm -rf "$STAGE"
  mkdir -p "$STAGE"
  DESTDIR="$STAGE" cmake --install "$BUILD"

  local extra
  extra="$(cd "$STAGE" && find . -mindepth 1 -maxdepth 1 ! -name usr; \
           [[ -d usr ]] && find usr -mindepth 1 -maxdepth 1 ! -name local)"
  if [[ -n "$extra" ]]; then
    echo "unexpected entries in the stage (only usr/local is allowed):" >&2
    echo "$extra" >&2
    die "stage layout check failed"
  fi

  log "verifying staged binaries"
  for f in darling darlingserver mldr; do
    p="$(find "$STAGE/usr/local" -type f -name "$f" | head -n1)"
    if [[ -z "$p" ]]; then echo "MISSING in stage: $f" >&2; bad=1; continue; fi
    local desc
    desc="$(file "$p")"
    echo "$desc"
    if ! grep -qE 'ELF 64-bit LSB.*x86-64' <<<"$desc"; then echo "NOT x86-64 ELF: $p" >&2; bad=1; fi
    elf_lines+="${p#"$STAGE"/}: ${desc#*: }"$'\n'
  done
  [[ -u "$STAGE/usr/local/bin/darling" ]] || { echo "bin/darling is not setuid" >&2; bad=1; }
  [[ "$bad" -eq 0 ]] || die "staged install verification failed"

  log "packing /out/$base.tar.zst"
  tar --numeric-owner --xattrs -C "$STAGE" -cf - usr/local | zstd -T0 -10 -f -o "$OUT/$base.tar.zst"
  ( cd "$OUT" && sha256sum "$base.tar.zst" >"$base.tar.zst.sha256" )

  local end_epoch end_human
  end_epoch="$(date +%s)"
  end_human="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  {
    echo "commit: $(git -C "$SRC" rev-parse HEAD)"
    echo "built: $START_HUMAN -> $end_human ($((end_epoch - START_EPOCH))s)"
    echo "base image: $BASE_IMAGE_DIGEST"
    echo "jobs: $JOBS"
    echo
    echo "## clang --version"
    clang --version
    echo
    echo "## CMakeCache"
    grep -E '^(CMAKE_SYSTEM_PROCESSOR|DARLING_ARCHS|DARLING_CROSS_BUILD|CMAKE_INSTALL_PREFIX|CMAKE_BUILD_TYPE|CMAKE_C_COMPILER_TARGET|CMAKE_CXX_COMPILER_TARGET|DARLING_BUILD_MACHO)[:=]' "$BUILD/CMakeCache.txt" || true
    echo
    echo "## patches applied to the source tree"
    darling_patches_manifest "$PATCHDIR"
    echo
    echo "## git submodule status --recursive"
    git -C "$SRC" submodule status --recursive
    echo
    echo "## ELF binaries (path relative to stage)"
    printf '%s' "$elf_lines"
    echo
    echo "## capabilities to re-apply on the target (paths relative to /usr/local)"
    echo "setcap: libexec/darling/usr/sbin/fseventsd cap_sys_admin+ep"
  } >"$OUT/$base.manifest.txt"
  step_time "package" "$t0"
  log "produced:"
  ls -l "$OUT/$base".*
}

main() {
  log "mode=$MODE jobs=$JOBS commit=$COMMIT"
  sync_sources
  configure
  case "$MODE" in
    configure) ;;
    targets)   build ;;
    full)      build; package ;;
    *) die "unknown MODE: $MODE" ;;
  esac
  log "TIME total: $(( $(date +%s) - START_EPOCH ))s"
  log "log: $LOG"
}

main "$@"
