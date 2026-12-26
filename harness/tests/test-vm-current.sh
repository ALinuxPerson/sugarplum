#!/usr/bin/env bash
# Offline test (no VM, no Docker) of harness/vm/vm-current.sh, through `vm-test.sh`, `vm-stage.sh` and `vm-deploy.sh` in a small
# fake repository: its build scripts write their sources into their outputs, vm-ssh.sh runs its command in a local directory that
# stands for the VM's home, and the runner is a stub that calls the real aqua_check_binaries. It checks that a test never runs
# on a binary that is not the current tree's: a changed, untracked or half-written source, another container image, a stale copy
# in dist/, on the VM, in a prefix or in the running compositor, a missing file and a failed build. And that nothing is
# built or copied when everything is current, and that another compositor tested on purpose is reported.
# shellcheck disable=SC2015,SC2016 # `a && b || fail` is meant so; the stubs and hooks expand their own variables
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
T=$(mktemp -d)
export T
trap 'rm -rf "$T"' EXIT
fail() { echo "FAIL: $*" >&2; echo "--- last output:" >&2; tail -25 "$T/out" >&2; exit 1; }
unset "${!SUGARPLUM_@}"

# --- the fake repository --------------------------------------------------------------------------------------------
r=$T/repo
mkdir -p "$r"/{harness/{vm,tools,tests,probes,macos-probe},session/sddm,compat/{src,shims},rust/{crates/ws/src,scripts},scripts,config/cache-allowlists,docs}
cp "$repo"/harness/vm/*.sh "$r/harness/vm/"
cp "$repo/harness/tools/tree-sig.py" "$r/harness/tools/"
cp "$repo"/scripts/{in-submodule,submodule-pin}.sh "$r/scripts/"
cp "$here/sugarplum-vm-binaries.sh" "$r/harness/tests/"
printf '%s\n' SUGARPLUM_HARNESS_DEBIAN_VM_USER=tester "SUGARPLUM_HARNESS_DEBIAN_VM_PASSWORD=\"a pass'word\"" SUGARPLUM_HARNESS_DEBIAN_VM_PORT=1 > "$r/.env"
echo 'one' > "$r/rust/crates/ws/src/main.rs"
for f in rust/{Cargo.toml,Cargo.lock,flake.nix,flake.lock} compat/build-lib.sh compat/src/a.c compat/shims/a.c harness/probes/a.c \
    harness/tests/sugarplum-vm-a.gdb harness/tests/sugarplum-vm-a.py session/sugarplum-session.sh \
    session/sddm/sugarplum.desktop session/sddm/sugarplum-sddm.conf harness/macos-probe/a.c \
    config/cache-allowlists/{dock-images,calculator-boundary-selection}.txt docs/a.md; do echo "$f" > "$r/$f"; done
# Each build logs its name, does what the file $T/hook says, and writes what it was built from.
cat > "$T/build-lib.sh" <<'SH'
set -e
cd "$T/repo" # rust's builds start in its folder
echo "$1" >> "$T/builds"
put() { mkdir -p "$(dirname "$1")"; { echo "$1"; cat rust/crates/ws/src/*.rs compat/*/*.c harness/probes/*.c; } > "$1"; chmod 755 "$1"; }
if [[ $1 == "$(cat "$T/hook-build" 2>/dev/null)" ]]; then eval "$(cat "$T/hook")"; fi
SH
builder() { # SCRIPT NAME OUTPUT...
    local script=$r/$1 name=$2
    shift 2
    { echo '#!/usr/bin/env bash'; echo "source $T/build-lib.sh $name"; for f in "$@"; do echo "put $f"; done; } > "$script"
    chmod 755 "$script"
}
builder rust/scripts/build-windowserver.sh windowserver dist/windowserver/sugarplum-windowserver
builder compat/build-overlays.sh overlays dist/overlays/System/Library/CoreServices/SystemVersion.plist \
    dist/overlays/usr/lib/lib{aqua-app-metadata-test,sugarplum-preference-access}.dylib
builder rust/scripts/build-mach-o.sh mach-o dist/mach-o/{libsugarplum-layer-readback.dylib,sugarplum-mach-relay}
builder harness/probes/build.sh probes dist/probes/{memory-entry-probe,skylight-client-probe,freadlink-probe,finder-services-probe}
# The overlay build first removes what an earlier one left, by the real script's own line.
clean=$(grep '^rm -rf "${overlay_dir:?}"/' "$repo/compat/build-overlays.sh")
sed -i.bak "2a\\
overlay_dir=dist/overlays; $clean" "$r/compat/build-overlays.sh"
builder compat/shims/build-finder-compat.sh finder dist/overlays/finder/{libsystem_eligibility,libfinder-page-trace}.dylib
builder compat/shims/build-apple-lsd.sh apple-lsd dist/apple-lsd/lsd/{launchservicesd,RunningBoard}
printf '#!/bin/sh\necho media/root\n' > "$r/harness/tools/launchservicesd-root.sh"
chmod 755 "$r/harness/tools/launchservicesd-root.sh"
builder compat/shims/build-apple-lsd-list.sh apple-lsd-list dist/apple-lsd/list/apple-lsd-list
builder compat/shims/build-apple-db.sh apple-db dist/apple-lsd/db/lsd
builder compat/shims/build-apple-icons.sh apple-icons dist/apple-lsd/icons/iconservicesd
builder scripts/build-dyld-probe.sh dyld-cache-probe dist/dyld-cache-probe
builder harness/macos-probe/build.sh trace dist/macos-probe/libsugarplum-trace.dylib
mkdir -p "$r/scripts/container"
echo probe > "$r/scripts/container/build-dyld-probe-inner.sh"
# darling and darling-dyld are only pinned, not checked out.
git init -q "$r"
pin() { git -C "$r" update-index --add --cacheinfo "160000,$2,$1"; } # NAME COMMIT
pin1=$(printf '1%.0s' {1..40}) pin2=$(printf '2%.0s' {1..40}) dyld1=$(printf 'd%.0s' {1..40}) dyld2=$(printf 'e%.0s' {1..40})
pin darling "$pin1"
pin darling-dyld "$dyld1"
darling="darling-${pin1:0:12}-x86_64-debian13"
for f in usr/local/bin/darling usr/local/bin/darlingserver usr/local/libexec/darling/usr/libexec/darling/mldr \
    usr/local/libexec/darling/usr/lib/dyld usr/local/libexec/darling/usr/sbin/iokitd; do
    mkdir -p "$T/vmroot/${f%/*}"
    echo "$f" > "$T/vmroot/$f"
done
mkdir "$r/dist"
# rust and compat are Git repositories of their own; here they need not be registered as submodules.
for d in "$r/rust" "$r/compat"; do
    git init -q "$d"
    git -C "$d" add .
    git -C "$d" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm one
done
tar --zstd -C "$T/vmroot" -cf "$r/dist/$darling.tar.zst" usr
printf 'commit: %s\nupstream: %s\n' "$pin1" "$pin2" > "$r/dist/$darling.manifest.txt"

# --- the fake VM ----------------------------------------------------------------------------------------------------
vm=$T/vm
mkdir -p "$vm" "$T/bin" "$T/vmbin"
cat > "$r/harness/vm/vm-ssh.sh" <<'SH'
#!/usr/bin/env bash
if [[ -e $T/vm-down ]]; then exit 255; fi
echo "${1:0:60}" | head -1 >> "$T/ssh"
cd "$T/vm" && HOME=$T/vm PATH=$T/vmbin:$PATH exec bash -c "$*"
SH
printf '#!/bin/sh\nshift\nexec "$@"\n' > "$T/vmbin/flock"
# The Darling files of the manifest are absolute: look for them in $T/vmroot.
cat > "$T/vmbin/sha256sum" <<SH
#!/usr/bin/env bash
set -o pipefail
if [[ \${*: -2:1} == -c ]]; then
    sed "s|  /|  $T/vmroot/|" "\${@: -1}" | $(command -v sha256sum) "\${@:1:\$#-1}" - | sed "s|^$T/vmroot||"
else
    exec $(command -v sha256sum) "\$@"
fi
SH
# Docker's answer is the images' layers; vm-test.sh samples no thermal state off macOS.
printf '#!/bin/sh\ncat "$T/layers"\n' > "$T/bin/docker"
printf '#!/bin/sh\necho Linux\n' > "$T/bin/uname"
# in-submodule.sh runs `nix develop . -c COMMAND...`.
printf '#!/bin/sh\nshift 3\nexec "$@"\n' > "$T/bin/nix"
echo layers1 > "$T/layers"
chmod 755 "$T"/bin/* "$T"/vmbin/* "$r"/harness/vm/*.sh
export PATH=$T/bin:$PATH
# The runner: installs two staged files in a prefix and "starts" the compositor, or the file that $T/running names.
cat > "$r/harness/tests/sugarplum-vm-apple-lsd.sh" <<'SH'
#!/usr/bin/env bash
set -Eeuo pipefail
work=$HOME/sugarplum-work stage=$HOME/sugarplum-work/stage logs=$HOME/logs prefix=$HOME/prefix
aqua_binaries_proc=$HOME/proc
mkdir -p "$logs" "$prefix/usr/lib" "$HOME/proc/7"
source "$stage/sugarplum-vm-binaries.sh"
cp "$stage/bootstrap/overlays/usr/lib/libsugarplum-layer-readback.dylib" "$prefix/usr/lib/"
cp "$stage/dist/experiments/big-sur-cache/dyld-cache-probe" "$prefix/usr/lib/dyld"
cp "$(cat "$T/running" 2>/dev/null || echo "${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}")" "$HOME/proc/7/exe"
eval "$(cat "$T/hook-runner" 2>/dev/null)"
aqua_check_binaries 7 "$prefix"
echo "RAN $*"
SH

run() { # COMMAND...: its output in $T/out, its status in $status; the builds and ssh calls of this command only
    : > "$T/builds"
    : > "$T/ssh"
    status=0
    "$@" > "$T/out" 2>&1 < /dev/null || status=$?
}
vm_test() { run "$r/harness/vm/vm-test.sh" "${@:-calculator}"; }
builds() { sort "$T/builds" | paste -sd' ' -; }
staged() { sed -n 's/^\[.*\] staging ~\///p' "$T/out" | sed 's|.*/||' | sort | paste -sd' ' -; }
said() { grep -qF -- "$1" "$T/out"; }
ran() { ((status == 0)) && said 'RAN native-events'; }
# The run stopped before the test: the runner's command never reached the VM.
stopped() { ((status != 0)) && ! grep -q '^export SUGARPLUM_HARNESS' "$T/ssh"; }
ws=$vm/sugarplum-work/bin/sugarplum-windowserver
all='apple-db apple-icons apple-lsd apple-lsd-list dyld-cache-probe finder mach-o overlays probes windowserver'

# --- current --------------------------------------------------------------------------------------------------------
vm_test
ran || fail 'the first run'
[[ $(builds) == "$all" ]] || fail "the first run built: $(builds)"
[[ $(cat "$ws") == *one* && -x $ws ]] || fail 'the compositor did not reach bin/'
said "BINARIES CURRENT manifest $(shasum -a 256 < "$vm/sugarplum-work/stage/manifest.sha256" | cut -d' ' -f1)" || fail 'no proof line'
said "BINARY OK $(shasum -a 256 < "$ws" | cut -d' ' -f1) $ws (running, pid 7)" || fail 'the compositor hash is not printed'
[[ $(grep -c '^BINARY OK' "$vm/logs/binaries.txt") == 3 ]] || fail 'the log directory lacks the compositor and the prefix files'
cmp -s "$vm/logs/manifest.sha256" "$vm/sugarplum-work/stage/manifest.sha256" || fail 'the log directory lacks the manifest'
for d in rust compat; do
    grep -qx "# submodule $d $(git -C "$r/$d" rev-parse HEAD)" "$vm/logs/manifest.sha256" || fail "the manifest does not name the commit of $d"
done
grep -qx "# submodule darling $pin1" "$vm/logs/manifest.sha256" && grep -qx "# submodule darling-dyld $dyld1" "$vm/logs/manifest.sha256" ||
    fail 'the manifest does not name the pins of darling and darling-dyld'
if grep -rq "pass'word\|vm-askpass" "$vm/logs"; then fail 'the logs mention the askpass script'; fi
[[ $(sh "$vm/sugarplum-work/stage/vm-askpass.sh") == "a pass'word" ]] || fail 'the askpass script'
[[ -z $(find "$vm" -name '.incoming*') && ! -e $r/target/vm-stage/manifest.sha256.files ]] || fail 'temporary files are left'

vm_test
ran && [[ -z $(builds) && -z $(staged) && $(wc -l < "$T/ssh") -eq 2 ]] || fail "a current tree: built '$(builds)', staged '$(staged)', $(wc -l < "$T/ssh") ssh calls"
run "$r/harness/vm/vm-stage.sh"
((status == 0)) && [[ -z $(builds) && $(wc -l < "$T/ssh") -eq 1 ]] || fail 'vm-stage on a current tree'

echo changed >> "$r/docs/a.md"
echo '# changed' >> "$r/harness/tests/sugarplum-vm-a.py"
vm_test
ran && [[ -z $(builds) && $(staged) == 'manifest.sha256 sugarplum-vm-a.py' ]] || fail "a harness change: built '$(builds)', staged '$(staged)'"

# --- sources and builds ---------------------------------------------------------------------------------------------
# Content decides, not the time: the changed source is as old as before.
touch -r "$r/rust/crates/ws/src/main.rs" "$T/time"
echo two > "$r/rust/crates/ws/src/main.rs"
touch -r "$T/time" "$r/rust/crates/ws/src/main.rs"
vm_test
ran && [[ $(builds) == 'mach-o windowserver' && $(cat "$ws") == *two* ]] || fail "a changed source: built '$(builds)'"
echo untracked > "$r/rust/crates/ws/src/new.rs"
vm_test
ran && [[ $(builds) == 'mach-o windowserver' && $(cat "$ws") == *untracked* ]] || fail "an untracked source: built '$(builds)'"
grep -qx "# submodule rust $(git -C "$r/rust" rev-parse HEAD)-dirty" "$vm/logs/manifest.sha256" || fail 'the manifest does not say that rust has changes'
# rustc is the one that rust/flake.lock pins, and only the Mac build uses it.
echo pin >> "$r/rust/flake.lock"
vm_test
ran && [[ $(builds) == mach-o ]] || fail "another Rust toolchain: built '$(builds)'"
mkdir -p "$r/rust/target/debug"
echo x > "$r/rust/target/debug/x.rs"
vm_test
ran && [[ -z $(builds) ]] || fail "Cargo's own output: built '$(builds)'"
echo 'channel' > "$r/rust/rust-toolchain.toml"
vm_test
ran && [[ $(builds) == 'mach-o windowserver' ]] || fail "a source that appeared: built '$(builds)'"
echo layers2 > "$T/layers"
vm_test
ran && [[ $(builds) == 'dyld-cache-probe windowserver' ]] || fail "another container image: built '$(builds)'"
echo old > "$r/dist/windowserver/sugarplum-windowserver"
vm_test
ran && [[ $(builds) == windowserver && $(cat "$ws") == *untracked* ]] || fail "another file in dist/: built '$(builds)'"

# Two libraries that the overlay build made once. The second is another build's now, so the old copy must not replace it.
strays=(System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight usr/lib/libsugarplum-layer-readback.dylib)
for f in "${strays[@]}"; do mkdir -p "$r/dist/overlays/${f%/*}"; echo old > "$r/dist/overlays/$f"; done
vm_test
ran && [[ $(builds) == overlays && ! -e $r/dist/overlays/${strays[0]} && ! -e $r/dist/overlays/${strays[1]} && \
    ! -e $vm/sugarplum-work/stage/bootstrap/overlays/${strays[0]} ]] || fail "a library in dist/ that is not built any more: built '$(builds)', staged '$(staged)'"
cmp -s "$r/dist/mach-o/libsugarplum-layer-readback.dylib" "$vm/sugarplum-work/stage/bootstrap/overlays/usr/lib/libsugarplum-layer-readback.dylib" \
    || fail 'the readback library on the VM is not the one in dist/mach-o'

# Each source rebuilds only what is made from it.
echo changed >> "$r/compat/src/a.c"
vm_test
ran && [[ $(builds) == 'finder overlays' ]] || fail "a changed overlay source: built '$(builds)'"
echo changed >> "$r/compat/shims/a.c"
vm_test
ran && [[ $(builds) == 'apple-db apple-icons apple-lsd apple-lsd-list' ]] || fail "a changed shim source: built '$(builds)'"
echo changed >> "$r/harness/probes/a.c"
vm_test
ran && [[ $(builds) == probes ]] || fail "a changed test program: built '$(builds)'"
# Without a directory of Apple's files there is no build, instead of one with an empty argument.
cp -p "$r/harness/tools/launchservicesd-root.sh" "$T/root.sh"
printf '#!/bin/sh\nexit 1\n' > "$r/harness/tools/launchservicesd-root.sh"
vm_test
stopped && [[ -z $(builds) ]] && said 'the build of apple-lsd failed' || fail "no launchservicesd: built '$(builds)'"
mv "$T/root.sh" "$r/harness/tools/launchservicesd-root.sh"
vm_test
ran && [[ $(builds) == apple-lsd ]] || fail "launchservicesd is back: built '$(builds)'"

hook() { echo "$1" > "$T/hook-build"; echo "$2" > "$T/hook"; } # NAME COMMANDS: what the build NAME does first
echo three > "$r/rust/crates/ws/src/main.rs"
hook windowserver 'exit 3'
vm_test
stopped && said 'the build of windowserver failed' || fail 'a failed build did not stop the test'
run "$r/harness/vm/vm-stage.sh"
((status != 0)) || fail 'vm-stage passed with a failed build'
hook mach-o 'put() { [[ $1 == *relay* ]] || { mkdir -p "$(dirname "$1")"; echo x > "$1"; }; }; rm -f dist/mach-o/sugarplum-mach-relay'
vm_test
stopped && said 'wrote no dist/mach-o/sugarplum-mach-relay' || fail 'a build without its output did not stop the test'
# The source changes while it is built, with its old content put back by the end: it is built once more.
echo again > "$r/rust/crates/ws/src/main.rs"
hook windowserver 'if [[ ! -e $T/once ]]; then touch "$T/once"; echo x > rust/crates/ws/src/main.rs; echo again > rust/crates/ws/src/main.rs; fi'
vm_test
ran && [[ $(builds) == 'mach-o windowserver windowserver' && $(cat "$ws") == *again* ]] || fail "a source written during its build: built '$(builds)'"
hook windowserver 'date +%s%N >> rust/crates/ws/src/new.rs'
echo four > "$r/rust/crates/ws/src/main.rs"
vm_test
stopped && said 'the sources keep changing' || fail 'sources that never rest did not stop the test'
rm "$T/hook"* "$r/rust/crates/ws/src/new.rs"
vm_test
ran && [[ $(cat "$ws") == *four* && $(cat "$ws") != *again* ]] || fail 'the run after a failure'

# --- the VM's copies ------------------------------------------------------------------------------------------------
echo stale > "$ws"
vm_test
ran && [[ -z $(builds) && $(staged) == sugarplum-windowserver && $(cat "$ws") == *four* ]] || fail "a stale compositor on the VM: staged '$(staged)'"
rm "$vm/sugarplum-work/stage/sugarplum-mach-relay"
echo x > "$vm/sugarplum-work/stage/vm-askpass.sh"
vm_test
ran && [[ $(staged) == sugarplum-mach-relay ]] && sh "$vm/sugarplum-work/stage/vm-askpass.sh" | grep -q word || fail "a missing file on the VM: staged '$(staged)'"
echo old > "$vm/sugarplum-work/stage/bootstrap/overlays/usr/lib/libgone.dylib"
vm_test
ran && [[ ! -e $vm/sugarplum-work/stage/bootstrap/overlays/usr/lib/libgone.dylib ]] || fail 'an overlay that is not built any more is still on the VM'
mv "$r/session/sddm/sugarplum.desktop" "$T/"
vm_test
stopped && said 'sugarplum.desktop is missing' || fail 'a missing file did not stop the test'
run "$r/harness/vm/vm-stage.sh"
((status != 0)) || fail 'vm-stage passed without a file'
mv "$T/sugarplum.desktop" "$r/session/sddm/"
echo other > "$T/vmroot/usr/local/bin/darlingserver"
vm_test
stopped && said 'just vm-bootstrap installs it): /usr/local/bin/darlingserver' || fail "another Darling on the VM did not stop the test"
echo usr/local/bin/darlingserver > "$T/vmroot/usr/local/bin/darlingserver"
mv "$r/compat/.git" "$T/compat.git"
vm_test
stopped && said 'compat is not checked out; run git submodule update --init' || fail 'a submodule without its files did not stop the test'
mv "$T/compat.git" "$r/compat/.git"
touch "$T/vm-down"
vm_test
stopped && said 'could not check the files on the VM' || fail 'an unreachable VM'
rm "$T/vm-down"

# --- the proof of the run -------------------------------------------------------------------------------------------
refused() { ((status != 0)) && said 'BINARIES STALE' && ! said 'RAN'; }
echo old-compositor > "$T/old"
echo "$T/old" > "$T/running"
vm_test
refused && said "BINARY STALE $(shasum -a 256 < "$T/old" | cut -d' ' -f1)" || fail 'a stale running compositor passed'
rm "$T/running"
echo 'mkdir -p "$prefix/a/b"; echo old > "$prefix/a/b/RunningBoard"' > "$T/hook-runner"
vm_test
refused && said "$vm/prefix/a/b/RunningBoard" || fail 'a stale file in the prefix passed'
rm -r "$vm/prefix"
echo 'echo old > "$stage/apple-lsd/RunningBoard"' > "$T/hook-runner"
vm_test
refused && said 'sugarplum-work/stage/apple-lsd/RunningBoard: FAILED' || fail 'a staged file changed before the run passed'
echo 'echo "# another run" >> "$stage/manifest.sha256"' > "$T/hook-runner"
vm_test
refused && said 'the manifest is not the one just vm-test staged' || fail 'another manifest passed'
rm "$T/hook-runner"
vm_test
ran || fail 'the run after stale files'
# Started by hand, without vm-test: it says that nobody compared the files with the working tree.
run env HOME="$vm" PATH="$T/vmbin:$PATH" bash "$vm/sugarplum-work/stage/sugarplum-vm-apple-lsd.sh"
((status == 0)) && said 'BINARIES UNKNOWN' && ! said 'BINARIES CURRENT' || fail 'a runner started by hand'

# --- another compositor on purpose ----------------------------------------------------------------------------------
before=$(cat "$ws")
echo five > "$r/rust/crates/ws/src/main.rs"
export SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$T/old
vm_test
ran && [[ $(builds) == mach-o && $(cat "$ws") == "$before" ]] || fail "the override: built '$(builds)'"
[[ $(grep -c '^\*\*\* NOT THE CURRENT TREE: the compositor is ' "$T/out") == 2 ]] || fail 'vm-test does not say it before and after the run'
said 'BINARIES NOT THE CURRENT TREE' && ! said 'BINARIES CURRENT' || fail 'the runner does not say that the compositor is another one'
grep -q "^NOT THE CURRENT TREE: the compositor is $T/old" "$vm/logs/binaries.txt" || fail 'the log directory does not name the other compositor'
vm_test sddm-session
stopped && said 'SDDM starts the compositor' || fail 'the override with a mode it cannot reach'
run "$r/harness/vm/vm-deploy.sh"
((status != 0)) && [[ ! -s $T/ssh ]] || fail 'the override was deployed'
SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$T/none vm_test
stopped && said "there is no file $T/none" || fail 'an override without a file'
unset SUGARPLUM_HARNESS_WINDOWSERVER_BIN
vm_test
ran && [[ $(cat "$ws") == *five* ]] && ! said 'NOT THE CURRENT TREE' || fail 'the run after the override'

# --- the pins of darling and darling-dyld ---------------------------------------------------------------------------
pin darling-dyld "$dyld2"
vm_test
ran && [[ $(builds) == dyld-cache-probe ]] && grep -qx "# submodule darling-dyld $dyld2" "$vm/logs/manifest.sha256" || fail "another probe commit: built '$(builds)'"
echo changed >> "$r/scripts/container/build-dyld-probe-inner.sh"
vm_test
ran && [[ $(builds) == dyld-cache-probe ]] || fail "another probe script: built '$(builds)'"
sed -i.bak "s/^commit: .*/commit: $pin2/" "$r/dist/$darling.manifest.txt"
vm_test
ran && said "*** NOT THE CURRENT TREE: Darling was built from $pin2" && said 'BINARIES NOT THE CURRENT TREE' || fail 'an archive of another commit is not reported'
mv "$r/dist/$darling.manifest.txt.bak" "$r/dist/$darling.manifest.txt"
pin darling "$pin2"
vm_test
stopped && [[ -z $(builds) ]] && said 'Darling has not been built from the pinned fork yet' && said 'run just build-darling' ||
    fail 'a pinned Darling without its archive did not stop the test'
git -C "$r" rm -q --cached darling
vm_test
stopped && said 'this repository pins no commit of darling' || fail 'a missing pin did not stop the test'
pin darling "$pin1"
vm_test
ran && ! said 'NOT THE CURRENT TREE' || fail 'the run after the pin came back'

# The tracer is built and staged for the runs that use it.
SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1 vm_test
ran && [[ $(builds) == trace && $(staged) == 'libsugarplum-trace.dylib manifest.sha256' ]] || fail "the tracer: built '$(builds)', staged '$(staged)'"

# --- the real runners -----------------------------------------------------------------------------------------------
for f in "$here"/sugarplum-vm-*.sh; do
    # These name the compositor without starting it. The last three ask a running one for a screenshot or its window list.
    case ${f##*/} in
        sugarplum-vm-binaries.sh | sugarplum-vm-gc.sh) continue ;;
        sugarplum-vm-backend.sh | sugarplum-vm-apple-skylight.sh | sugarplum-vm-dock-launch.sh) continue ;;
    esac
    if grep -q 'bin/sugarplum-windowserver' "$f"; then
        grep -q '^ *\(logs=[^ ]* \)\{0,1\}aqua_check_binaries ' "$f" || fail "${f##*/} starts the compositor without aqua_check_binaries"
    fi
done
# A script that a runner sources or runs from the stage exists here under that name, so vm_file_table, which stages every
# harness/tests/sugarplum-vm-*, has it.
for f in $(grep -ohE '\$\{?stage(:-[^}]*)?\}?/sugarplum-vm-[a-z0-9-]+\.(sh|py|gdb)' "$here"/sugarplum-vm-*.sh | sed 's|.*/||' | sort -u); do
    [[ -s $here/$f ]] || fail "a runner uses \$stage/$f, which is not in harness/tests"
done
echo 'vm-current: ok'
