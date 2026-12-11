# shellcheck shell=bash
# darling-patches.sh - shared helpers for resetting the Darling source tree and applying
# aqua4darling's local patches. Source this file; it defines functions only.
#
# Patch layout: <PATCHDIR>/series lists one patch per line, relative to PATCHDIR ('#' comments
# and blank lines allowed). The directory part of a patch path is the git repository inside the
# Darling tree the patch applies to (e.g. src/external/darlingserver); no directory means the
# Darling superproject itself.

_dp_err() { printf 'ERROR: %s\n' "$*" >&2; }

# darling_reset_tree SRC: discard all local changes in the Darling tree and its submodules.
darling_reset_tree() {
  local src="$1"
  echo "WARNING: resetting the Darling source tree $src; local changes there are discarded" >&2
  git -C "$src" reset --hard -q || return 1
  git -C "$src" clean -fdq || return 1
  git -C "$src" submodule update --init --recursive --force || return 1
  # Patches that add files leave them untracked, so clean as well as reset.
  git -C "$src" submodule foreach --recursive 'git reset --hard -q && git clean -fdq' >/dev/null || return 1
}

# _darling_series_entries PATCHDIR: print the series entries (comments and blanks removed).
_darling_series_entries() {
  local patchdir="$1" line
  [[ -f "$patchdir/series" ]] || return 0
  while IFS= read -r line || [[ -n "$line" ]]; do
    line="${line%%#*}"
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%"${line##*[![:space:]]}"}"
    [[ -n "$line" ]] && printf '%s\n' "$line"
  done <"$patchdir/series"
  return 0
}

# darling_apply_patches SRC PATCHDIR: apply every patch of the series with git apply.
darling_apply_patches() {
  local src="$1" patchdir="$2" entry dir
  local n=0
  while IFS= read -r entry; do
    dir="$(dirname "$entry")"
    [[ "$dir" != "." ]] || dir=""
    if [[ ! -f "$patchdir/$entry" ]]; then
      _dp_err "patch listed in $patchdir/series does not exist: $entry"
      return 1
    fi
    if [[ ! -d "$src/$dir" ]]; then
      _dp_err "patch $entry: target repository $src/$dir does not exist"
      return 1
    fi
    if ! git -C "$src/$dir" apply --check "$patchdir/$entry"; then
      _dp_err "patch $entry does not apply to ${dir:-the Darling superproject}"
      return 1
    fi
    git -C "$src/$dir" apply "$patchdir/$entry" || { _dp_err "failed to apply patch $entry"; return 1; }
    echo "applied patch: $entry"
    n=$((n + 1))
  done < <(_darling_series_entries "$patchdir")
  echo "applied $n patch(es)"
}

# darling_patches_manifest PATCHDIR: print 'patch: <sha256> <path>' for each series entry.
darling_patches_manifest() {
  local patchdir="$1" entry sum
  while IFS= read -r entry; do
    if command -v sha256sum >/dev/null 2>&1; then
      sum="$(sha256sum "$patchdir/$entry" | awk '{print $1}')"
    else
      sum="$(shasum -a 256 "$patchdir/$entry" | awk '{print $1}')"
    fi
    echo "patch: $sum $entry"
  done < <(_darling_series_entries "$patchdir")
}
