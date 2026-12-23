#!/usr/bin/env bash
# build-legacy-skylight.sh - build our own SkyLight, which this repository no longer has the source of, from a pinned commit.
# Runs overlays/build-compat-overlays.sh of commit PIN on an export of that commit in target/legacy-skylight/, and copies
# only its two SkyLight files (SkyLight and SkyLightStock) into the overlay directory: dist/overlays, or
# SUGARPLUM_BUILD_OVERLAY_DIR. The VM runners whose apps do not run on Apple's SkyLight yet load them (goal 27 in
# docs/roadmap-backlog.md); overlays/build-compat-overlays.sh calls this script.
# Skips the build when target/legacy-skylight/PIN.sha256, written after each build, matches the files. Delete
# target/legacy-skylight to build again. A rebuild has the same code, but not the same hash if the repository moved:
# the debug map names the object files by absolute path.
set -Eeuo pipefail

PIN=1dfc727838a0b3134c6ed788b876a156d4f322fa
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(dirname "$SCRIPT_DIR")"
WORK="$REPO_DIR/target/legacy-skylight"
SOURCE="$WORK/source"
BUILT="$WORK/overlays"
STAMP="$WORK/$PIN.sha256"
TARBALL=darling-24865bfc2675-x86_64-debian13.tar.zst
FILES_DIR=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A

log() { printf 'legacy SkyLight: %s\n' "$*"; }
die() { printf 'legacy SkyLight: ERROR: %s\n' "$*" >&2; exit 1; }

case ${1:-} in
  "") ;;
  -h|--help) echo "Usage: ${0##*/}  (see the header comment)"; exit 0 ;;
  *) die "unknown option: $1" ;;
esac

out="${SUGARPLUM_BUILD_OVERLAY_DIR:-"$REPO_DIR/dist/overlays"}/$FILES_DIR"

# Whether the two files in a directory are the ones the stamp was written for.
matches() { [[ -s $STAMP && -d $1 ]] && (cd "$1" && shasum -a 256 --status -c "$STAMP" 2>/dev/null); }

if matches "$out"; then
  log "already built from ${PIN:0:7}"
  exit 0
fi

if ! matches "$BUILT/$FILES_DIR"; then
  git=git
  "$git" -C "$REPO_DIR" rev-parse --git-dir >/dev/null 2>&1 || git=/Library/Developer/CommandLineTools/usr/bin/git
  "$git" -C "$REPO_DIR" cat-file -e "$PIN^{commit}" 2>/dev/null ||
    die "commit $PIN is not in this clone; fetch it with: git fetch origin $PIN"
  [[ -s $REPO_DIR/dist/$TARBALL ]] || die "dist/$TARBALL is missing; run scripts/cross-build-darling.sh"

  log "building from ${PIN:0:7} in ${WORK#"$REPO_DIR"/}"
  rm -rf "$SOURCE" "$BUILT" "$STAMP"
  mkdir -p "$SOURCE/dist"
  "$git" -C "$REPO_DIR" archive "$PIN" | tar -xf - -C "$SOURCE"
  ln -s "$REPO_DIR/dist/$TARBALL" "$SOURCE/dist/$TARBALL"
  SUGARPLUM_BUILD_OVERLAY_DIR="$BUILT" bash "$SOURCE/overlays/build-compat-overlays.sh"
  (cd "$BUILT/$FILES_DIR" && shasum -a 256 SkyLight SkyLightStock) > "$STAMP.tmp"
  mv -f "$STAMP.tmp" "$STAMP"
  # Its cargo target directory is about 450 MB, and only another PIN would need the export again.
  rm -rf "$SOURCE"
fi

mkdir -p "$out"
install -m 0755 "$BUILT/$FILES_DIR/SkyLight" "$BUILT/$FILES_DIR/SkyLightStock" "$out/"
log "wrote $out from ${PIN:0:7}"
