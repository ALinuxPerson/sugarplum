# shellcheck shell=bash
# darling-sources.sh - bring a source tree of Darling to one commit of our fork, submodules included. Source this file; it
# defines functions only. scripts/container/cross-build-inner.sh (the tree in the Docker volume) and
# scripts/bootstrap-debian13.sh use it.

darling_upstream_url=https://github.com/darlinghq/darling.git

_ds_err() { printf 'ERROR: %s\n' "$*" >&2; }

# darling_sync SRC URL COMMIT: make SRC the tree of COMMIT from the repository URL, cloning it if it is not there. Local
# changes and untracked files are discarded, but ignored files stay. A file that does not change is not written, so a build
# afterwards compiles only what did. COMMIT may be abbreviated.
# SRC can come from another repository (upstream) and have changes: it ends the same way as a new clone.
darling_sync() {
  local src="$1" url="$2" commit="$3" want out
  # LFS transfers from GitHub occasionally stall at 0 bytes; make them time out and retry.
  git config --global lfs.activitytimeout 60
  git config --global lfs.dialtimeout 30
  git config --global lfs.transfer.maxretries 8
  # The filters must be on for every checkout below, or a submodule would get LFS pointers for files.
  git lfs install --skip-repo || return 1

  if [[ ! -e "$src/.git" ]]; then
    echo "cloning $url"
    git clone --no-checkout "$url" "$src" || return 1
  fi
  git -C "$src" remote set-url origin "$url" || return 1
  echo "fetching from $url"
  # Not the submodules yet: they still have the addresses of the commit that is checked out.
  git -C "$src" fetch --quiet --prune --no-recurse-submodules origin || return 1
  if [[ "$commit" =~ ^[0-9a-f]{40}$ ]] && ! git -C "$src" cat-file -e "$commit^{commit}" 2>/dev/null; then
    git -C "$src" fetch --no-recurse-submodules origin "$commit" \
      || { _ds_err "$url does not have the commit $commit (is it pushed?)"; return 1; }
  fi
  want="$(git -C "$src" rev-parse --verify --quiet "$commit^{commit}")" \
    || { _ds_err "$url does not have the commit $commit"; return 1; }

  echo "WARNING: resetting the Darling source tree $src to $want; local changes there are discarded" >&2
  # Git writes a file again if only its times or inode are not the ones it noted, unless it compares the content first.
  git -C "$src" update-index -q --refresh >/dev/null || true
  git -C "$src" submodule --quiet foreach --recursive 'git update-index -q --refresh >/dev/null || true' || true
  git -C "$src" checkout --quiet --force --detach "$want" || return 1
  # -ff: also the folders of submodules that this commit does not have.
  git -C "$src" clean -ffdq || return 1
  # The addresses and commits of nested submodules are known only once the outer ones are checked out, so sync twice.
  git -C "$src" submodule --quiet sync --recursive || return 1
  git -C "$src" submodule update --init --force || return 1
  git -C "$src" submodule --quiet sync --recursive || return 1
  git -C "$src" submodule update --init --recursive --force || return 1
  git -C "$src" submodule --quiet foreach --recursive 'git reset --hard -q && git clean -ffdq' || return 1
  git -C "$src" lfs pull || return 1

  [[ "$(git -C "$src" rev-parse HEAD)" == "$want" ]] || { _ds_err "$src is not at $want"; return 1; }
  # A line that does not start with a space: not checked out, at another commit, or in conflict.
  out="$(git -C "$src" submodule status --recursive)" || return 1
  out="$(grep -v '^ ' <<<"$out" || true)"
  [[ -z "$out" ]] || { _ds_err "submodules that are not at their pin:"; echo "$out" >&2; return 1; }
  out="$(git -C "$src" status --porcelain --ignore-submodules=none)" || return 1
  [[ -z "$out" ]] || { _ds_err "$src has changes after the reset:"; echo "$out" >&2; return 1; }
  echo "the Darling sources are at $want"
}

# darling_fetch_upstream SRC: update refs/remotes/upstream/master, which only darling_origin_lines reads.
darling_fetch_upstream() {
  git -C "$1" fetch --quiet --no-tags --no-recurse-submodules "$darling_upstream_url" +refs/heads/master:refs/remotes/upstream/master
}

# darling_origin_lines SRC: for the manifest, the upstream commit that SRC's HEAD builds on and our commits on top of it.
darling_origin_lines() {
  local src="$1" base
  if base="$(git -C "$src" merge-base HEAD refs/remotes/upstream/master 2>/dev/null)"; then
    echo "upstream: $base"
    git -C "$src" log --reverse --format='ours: %H %s' "$base..HEAD"
  else
    echo "upstream: unknown (its master branch could not be fetched)"
  fi
}
