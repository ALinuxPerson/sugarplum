#!/usr/bin/env bash
# Offline test of submodule-pin.sh, lib/darling-sources.sh and container/build-dyld-probe-inner.sh with small repositories that
# stand for upstream and our forks. The source tree starts as the old build volume was: cloned from upstream, with its relative
# submodule addresses, patches applied to it and files that Git does not know. Nothing is compiled: cmake and git-lfs are stubs.
# shellcheck disable=SC2015,SC2016 # `a && b || fail` is meant so; the stub expands its own variables
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
T=$(cd "$T" && pwd -P)
trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL: $*" >&2; echo '--- last output:' >&2; tail -25 "$T/out" >&2; exit 1; }
# shellcheck disable=SC2046 # a list of names
unset $(git rev-parse --local-env-vars)
export HOME=$T/home GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=$T/home/.gitconfig
mkdir -p "$HOME" "$T/bin"
git config --global user.name t
git config --global user.email t@example.invalid
git config --global init.defaultBranch master
git config --global advice.detachedHead false
git config --global protocol.file.allow always
printf '#!/bin/sh\nexit 0\n' > "$T/bin/git-lfs"
chmod 755 "$T/bin/git-lfs"
export PATH=$T/bin:$PATH
# shellcheck source=lib/darling-sources.sh
source "$here/lib/darling-sources.sh"

commit() { git -C "$1" add -A; git -C "$1" commit -qm "$2"; } # REPO MESSAGE
head_of() { git -C "$1" rev-parse HEAD; }
said() { grep -qF -- "$1" "$T/out"; }

# --- upstream and the forks ------------------------------------------------------------------------------------------
up=$T/upstream our=$T/our
mkdir -p "$up" "$our"
for m in nested libcxx darlingserver darling-dyld later darling; do git init -q "$up/$m.git"; done
echo n > "$up/nested.git/n"; commit "$up/nested.git" one
echo c > "$up/libcxx.git/c"; git -C "$up/libcxx.git" submodule --quiet add ../nested.git third_party/nested; commit "$up/libcxx.git" one
printf 'server\n' > "$up/darlingserver.git/server.c"; echo same > "$up/darlingserver.git/same.c"; commit "$up/darlingserver.git" one
mkdir "$up/darling-dyld.git/src"
echo 'stock a' > "$up/darling-dyld.git/src/a.cpp"; echo 'stock b' > "$up/darling-dyld.git/b.cpp"; echo o > "$up/darling-dyld.git/o.cpp"
commit "$up/darling-dyld.git" one
echo l > "$up/later.git/l"; commit "$up/later.git" one
echo loader > "$up/darling.git/loader.c"; echo other > "$up/darling.git/other.c"; echo 'build/' > "$up/darling.git/.gitignore"
for m in libcxx darlingserver darling-dyld; do git -C "$up/darling.git" submodule --quiet add "../$m.git" "src/external/${m#darling-}"; done
commit "$up/darling.git" upstream
base=$(head_of "$up/darling.git")
# Upstream went on, with another submodule.
git -C "$up/darling.git" submodule --quiet add ../later.git src/external/later
commit "$up/darling.git" later

fork() { git clone -q "$up/$1.git" "$our/$1.git"; git -C "$our/$1.git" checkout -q -b "$2" "${3:-HEAD}"; } # NAME BRANCH [COMMIT]
fork darlingserver sugarplum
echo ours > "$our/darlingserver.git/server.c"; commit "$our/darlingserver.git" ours
fork darling-dyld cache-probe
stock=$(head_of "$our/darling-dyld.git")
echo 'probe DARLING_DYLD_CACHE_PROBE_IMAGE' > "$our/darling-dyld.git/src/a.cpp"; echo 'probe b' > "$our/darling-dyld.git/b.cpp"
commit "$our/darling-dyld.git" probe
probe=$(head_of "$our/darling-dyld.git")
fork darling sugarplum "$base"
echo 'loader, decrypting' > "$our/darling.git/loader.c"; echo new > "$our/darling.git/dsmos.c"
commit "$our/darling.git" 'mldr: decrypt'
(
    cd "$our/darling.git"
    git config -f .gitmodules submodule.src/external/libcxx.url "$up/libcxx.git"
    git config -f .gitmodules submodule.src/external/darlingserver.url "$our/darlingserver.git"
    git config -f .gitmodules submodule.src/external/dyld.url "$our/darling-dyld.git"
    git add .gitmodules
    git update-index --cacheinfo "160000,$(head_of "$our/darlingserver.git"),src/external/darlingserver"
    git commit -qm 'Use our forks'
)
pin=$(git -C "$our/darling.git" rev-parse sugarplum)
# A server's repository has no work tree in the way; the default branch of the fork is not ours.
git -C "$our/darling.git" checkout -q -f master

# --- the tree of the old volume ---------------------------------------------------------------------------------------
old=$T/old
git clone -q --recursive "$up/darling.git" "$old"
git -C "$old" checkout -q -f "$base" # leaves the folder of `later`
[[ -e $old/src/external/later/l ]] || fail 'the setup lacks the folder of a submodule that the pin does not have'
echo 'loader, decrypting' > "$old/loader.c"; echo new > "$old/dsmos.c"; echo x > "$old/stray"
echo patched > "$old/src/external/darlingserver/server.c"; echo x > "$old/src/external/darlingserver/stray"
echo x > "$old/src/external/libcxx/third_party/nested/stray"
echo edited > "$old/src/external/libcxx/c"
mkdir "$old/build"; echo object > "$old/build/o"
find "$old" -type f -not -path '*/.git/*' -exec touch -t 202601010000 {} +
touch -t 202601020000 "$T/marker"

synced() { # SRC: it is the pin, with the submodules and their addresses
    [[ $(head_of "$1") == "$pin" && $(cat "$1/loader.c") == 'loader, decrypting' && $(cat "$1/dsmos.c") == new ]] || fail "$1 is not the pin"
    [[ $(cat "$1/src/external/darlingserver/server.c") == ours && $(head_of "$1/src/external/dyld") == "$stock" ]] || fail "$1: the submodules are not the pinned ones"
    [[ $(cat "$1/src/external/libcxx/c") == c && $(cat "$1/src/external/libcxx/third_party/nested/n") == n ]] || fail "$1: the nested submodule"
    [[ -z $(git -C "$1" status --porcelain --ignore-submodules=none) ]] || fail "$1 has changes"
    [[ $(git -C "$1" remote get-url origin) == "$our/darling.git" && $(git -C "$1/src/external/darlingserver" remote get-url origin) == "$our/darlingserver.git" &&
        $(git -C "$1/src/external/libcxx" remote get-url origin) == "$up/libcxx.git" ]] || fail "$1: the addresses"
    [[ -z $(find "$1" -name stray) && ! -e $1/src/external/later ]] || fail "$1 has files that are not in the pin"
}
darling_sync "$old" "$our/darling.git" "$pin" > "$T/out" 2>&1 || fail 'the old tree did not sync'
synced "$old"
[[ $(cat "$old/build/o") == object ]] || fail 'an ignored file is gone'
written=$(cd "$old" && find . -type f -newer "$T/marker" -not -path '*/.git/*' -not -name .git | LC_ALL=C sort | paste -sd' ' -)
[[ $written == './.gitmodules ./dsmos.c ./loader.c ./src/external/darlingserver/server.c ./src/external/libcxx/c' ]] || fail "sync wrote: $written"

# Again: nothing is written.
find "$old" -type f -not -path '*/.git/*' -exec touch -t 202601010000 {} +
darling_sync "$old" "$our/darling.git" "${pin:0:12}" > "$T/out" 2>&1 || fail 'the second sync, with a short commit'
synced "$old"
[[ -z $(find "$old" -type f -newer "$T/marker" -not -path '*/.git/*' -not -name .git) ]] || fail 'a second sync wrote files'

darling_sync "$T/new" "$our/darling.git" "$pin" > "$T/out" 2>&1 || fail 'a new clone'
synced "$T/new"
[[ $(cd "$T/new" && find . -type f -not -path '*/.git/*' | sort) == $(cd "$old" && find . -type f -not -path '*/.git/*' -not -path './build/*' | sort) ]] || fail 'a new clone and an old tree differ'
none=$(printf '0%.0s' {1..40})
if darling_sync "$old" "$our/darling.git" "$none" > "$T/out" 2>&1; then fail 'a commit that the fork does not have'; fi
said "does not have the commit $none" || fail 'the message about a missing commit'
synced "$old"
# A file that Git cannot make clean stops the build.
printf '#!/bin/sh\ncase "$1" in pull) echo x > stray ;; esac\n' > "$T/bin/git-lfs"
if darling_sync "$old" "$our/darling.git" "$pin" > "$T/out" 2>&1; then fail 'a changed tree passed'; fi
said 'has changes after the reset' && said '?? stray' || fail 'the message about a changed tree'
printf '#!/bin/sh\nexit 0\n' > "$T/bin/git-lfs"
rm "$old/stray"

# --- the manifest ------------------------------------------------------------------------------------------------------
[[ $(darling_origin_lines "$T/new") == 'upstream: unknown'* ]] || fail 'the upstream commit is not known yet'
# shellcheck disable=SC2034 # read by darling_fetch_upstream
darling_upstream_url=$up/darling.git
darling_fetch_upstream "$old" > "$T/out" 2>&1 || fail 'the fetch from upstream'
[[ $(darling_origin_lines "$old") == "upstream: $base
ours: $(git -C "$old" rev-parse HEAD~1) mldr: decrypt
ours: $pin Use our forks" ]] || fail "the manifest lines: $(darling_origin_lines "$old")"

# --- the dyld probe -----------------------------------------------------------------------------------------------------
dyld=$old/src/external/dyld
mkdir -p "$T/build/src/external/dyld" "$T/probe"
# Stands for the build: dyld is its sources.
cat > "$T/bin/cmake" <<'SH'
#!/bin/sh
echo "cmake $*"
cat "$T/old/src/external/dyld/src/a.cpp" "$T/old/src/external/dyld/b.cpp" > "$T/build/src/external/dyld/dyld"
eval "$(cat "$T/hook" 2>/dev/null)"
SH
chmod 755 "$T/bin/cmake"
export T
probe() { # DARLING PROBE
    find "$dyld" -type f -exec touch -t 202601010000 {} +
    rm -f "$T/probe/dyld-cache-probe"
    status=0
    bash "$here/container/build-dyld-probe-inner.sh" "$old" "$T/build" "$T/probe" "$1" "$2" "$our/darling-dyld.git" > "$T/out" 2>&1 || status=$?
}
stock_is_back() {
    [[ $(cat "$dyld/src/a.cpp") == 'stock a' && $(cat "$dyld/b.cpp") == 'stock b' && -z $(git -C "$dyld" status --porcelain) && $(head_of "$dyld") == "$stock" ]] || fail "$1: the stock sources are not back"
}
probe "$pin" "$probe"
((status == 0)) && [[ $(cat "$T/probe/dyld-cache-probe") == $'probe DARLING_DYLD_CACHE_PROBE_IMAGE\nprobe b' ]] || fail 'the probe build'
said "cmake --build $T/build -j 8 --target system_loader" || fail 'the build command'
stock_is_back 'after the build'
[[ $(cd "$dyld" && find . -type f -newer "$T/marker" -name '*.cpp' | LC_ALL=C sort | paste -sd' ' -) == './b.cpp ./src/a.cpp' ]] || fail 'the restored files, and only they, must be new'
echo 'exit 7' > "$T/hook"
probe "$pin" "$probe"
((status == 7)) && [[ ! -e $T/probe/dyld-cache-probe ]] || fail "a failed build: status $status"
stock_is_back 'after a failed build'
echo 'kill -TERM "$PPID"' > "$T/hook"
probe "$pin" "$probe"
((status == 143)) || fail "a terminated build: status $status"
stock_is_back 'after a terminated build'
echo 'echo plain > "$T/build/src/external/dyld/dyld"' > "$T/hook"
probe "$pin" "$probe"
((status != 0)) && said 'lacks the cache probe' || fail 'a dyld without the probe passed'
stock_is_back 'after the final check'
rm "$T/hook"

probe "$none" "$probe"
((status != 0)) && said 'run just build-darling first' || fail 'sources at another commit than the pin'
probe "$pin" "$none"
((status != 0)) && said "does not have the commit $none" || fail 'a probe commit that is not in the fork'
echo edited >> "$dyld/o.cpp"
probe "$pin" "$probe"
((status != 0)) && said 'is not the clean commit' || fail 'changed dyld sources'
git -C "$dyld" checkout -q o.cpp
git -C "$our/darling-dyld.git" checkout -q -b two
echo more >> "$our/darling-dyld.git/b.cpp"; commit "$our/darling-dyld.git" two
probe "$pin" "$(head_of "$our/darling-dyld.git")"
((status != 0)) && said 'is not one commit on top of' && ! said 'cmake --build' || fail 'a probe commit with another parent'
git -C "$our/darling-dyld.git" checkout -q -b adds "$stock"
echo new > "$our/darling-dyld.git/new.cpp"; commit "$our/darling-dyld.git" adds
probe "$pin" "$(head_of "$our/darling-dyld.git")"
((status != 0)) && said 'may only change files that exist' || fail 'a probe commit that adds a file'
stock_is_back 'after the refusals'

# --- submodule-pin.sh ----------------------------------------------------------------------------------------------------
git init -q "$T/meta"
mkdir "$T/meta/scripts"
cp "$here/submodule-pin.sh" "$T/meta/scripts/"
pin_sh=$T/meta/scripts/submodule-pin.sh
if "$pin_sh" darling > "$T/out" 2>&1; then fail 'a repository without the pin'; fi
said 'pins no commit of darling' || fail 'the message about a missing pin'
git -C "$T/meta" update-index --add --cacheinfo "160000,$pin,darling"
git config -f "$T/meta/.gitmodules" submodule.darling.url https://example.invalid/darling.git
[[ $("$pin_sh" darling) == "$pin" && $("$pin_sh" darling url) == https://example.invalid/darling.git ]] || fail 'the pin or its address'
if "$pin_sh" darling-dyld url > "$T/out" 2>&1; then fail 'a submodule without an address'; fi
rm -rf "$T/meta/.git"
if "$pin_sh" darling > "$T/out" 2>&1; then fail 'a folder that is not a repository'; fi
said 'is not a Git repository' || fail 'the message without a repository'
echo 'darling-sources: ok'
