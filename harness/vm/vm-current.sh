#!/usr/bin/env bash
# Sourced by vm-test.sh, vm-stage.sh, vm-deploy.sh and vm-bootstrap.sh: makes the files the VM runs the ones of the current
# working tree. vm_make_current does it all: it builds what is out of date, copies what differs on the VM and sets
# VM_MANIFEST. A failed build or copy, or a missing file, ends the script. When everything is current it costs a few seconds:
# local hashing and one ssh call.
#
# 1. Builds. vm_build_table is the only list of builds. A build is current when its record in target/vm-builds/NAME has the
#    signature of its sources (content, not mtime; untracked files count), its toolchain or container image, and its output.
#    The record is written only if no source was written while the build ran; otherwise it is built again. Documentation and
#    VM-side scripts are not sources, so changing them builds nothing. Delete target/vm-builds to build everything again.
# 2. Files. vm_file_table is the only list of files copied to the VM. Their sha256 hashes form the manifest
#    (stage/manifest.sha256 on the VM). The VM checks its own files against it, and only those that differ are copied, under a
#    temporary name and then renamed.
# 3. Proof. vm-test.sh passes the manifest's hash to the runner, and aqua_check_binaries
#    (harness/tests/sugarplum-vm-binaries.sh) fails the run unless the staged files, the prefix and the running compositor
#    match it.
#
# To test another compositor on purpose: SUGARPLUM_HARNESS_WINDOWSERVER_BIN=PATH-ON-THE-MAC just vm-test MODE. The compositor
# is then not built, PATH is copied to stage/override/ (bin/ stays as it is), and vm-test, the runner and the manifest say
# `NOT THE CURRENT TREE`. They also say it when the archive in dist/ is not of the Darling commit that the submodule pins.
#
# Needs $here (harness/vm), and vm-env.sh sourced with the VM selected. Changes to the repository root.
# shellcheck disable=SC2154,SC2034

vm_override=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-}
if [[ -n $vm_override && $vm_override != /* ]]; then vm_override=$PWD/$vm_override; fi
vm_override_dest=sugarplum-work/stage/override/sugarplum-windowserver
root=$(cd "$here/../.." && pwd)
cd "$root" || exit 1
log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die() { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }
# shellcheck source=vm-trees.sh
. "$here/vm-trees.sh"

# The submodules that the VM's files are built from.
vm_submodules=(rust compat)
vm_check_submodules() {
    local name
    for name in "${vm_submodules[@]}"; do
        [[ -e $name/.git ]] || die "$name is not checked out; run git submodule update --init"
    done
}
vm_check_submodules

# ---------------------------------------------------------------- builds
# Darling and its dyld are built from the commits that these submodules pin, which need not be checked out.
vm_darling_pin=$(scripts/submodule-pin.sh darling) || exit 1
vm_dyld_pin=$(scripts/submodule-pin.sh darling-dyld) || exit 1
vm_darling=darling-${vm_darling_pin:0:12}-x86_64-debian13
vm_check_darling() {
    [[ -s dist/$vm_darling.tar.zst && -s dist/$vm_darling.manifest.txt ]] ||
        die "Darling has not been built from the pinned fork yet (dist/$vm_darling.tar.zst or its manifest is missing); run just build-darling"
}
# The files of the Darling archive that are compared with the Darling installed on the VM.
vm_darling_files=(usr/local/bin/darling usr/local/bin/darlingserver usr/local/libexec/darling/usr/libexec/darling/mldr
    usr/local/libexec/darling/usr/lib/dyld usr/local/libexec/darling/usr/sbin/iokitd)

# "name|toolchain|outputs|sources|command", from the repository root. The toolchain is `mac` (Apple's clang and
# SDK; rustc is the one rust/flake.lock pins, a source of the build that uses it), `none`, or container images. A source that does not exist counts too: once it appears, the build is out of date. No
# two builds may have an output in common, because each signs its own. The command is signed with the toolchain, so the commits
# in the comment of dyld-cache-probe count as its sources: the pinned probe, and the Darling it is built in.
vm_build_table() {
    local rust='rust/crates rust/Cargo.toml rust/Cargo.lock rust/.cargo rust/rust-toolchain rust/rust-toolchain.toml'
    local cross=sugarplum/cross-build:debian13
    if [[ -z $vm_override ]]; then
        echo "windowserver|sugarplum/windowserver-build:debian13|dist/windowserver/sugarplum-windowserver|$rust rust/scripts/build-windowserver.sh|rust/scripts/build-windowserver.sh dist/windowserver"
    fi
    cat <<EOF
mach-o|mac|dist/mach-o/libsugarplum-layer-readback.dylib dist/mach-o/sugarplum-mach-relay|$rust rust/flake.nix rust/flake.lock rust/scripts/build-mach-o.sh|scripts/in-submodule.sh rust scripts/build-mach-o.sh "\$PWD/dist/mach-o"
overlays|mac|dist/overlays/System dist/overlays/usr|compat/src compat/build-lib.sh compat/build-overlays.sh|compat/build-overlays.sh dist/overlays
finder|mac|dist/overlays/finder|compat/src compat/build-lib.sh compat/shims/build-finder-compat.sh|compat/shims/build-finder-compat.sh dist/overlays
apple-lsd|mac|dist/apple-lsd/lsd|compat/shims compat/build-lib.sh harness/tools/launchservicesd-root.sh|root=\$(harness/tools/launchservicesd-root.sh) && compat/shims/build-apple-lsd.sh "\$root" dist/apple-lsd
apple-lsd-list|mac|dist/apple-lsd/list|compat/shims compat/build-lib.sh|compat/shims/build-apple-lsd-list.sh dist/apple-lsd
apple-db|mac|dist/apple-lsd/db|compat/shims compat/build-lib.sh|compat/shims/build-apple-db.sh media/lsd-probe/out/20G1443__MacOS dist/apple-lsd
apple-icons|mac|dist/apple-lsd/icons|compat/shims compat/build-lib.sh|compat/shims/build-apple-icons.sh media/icons/out/20G1443__MacOS dist/apple-lsd
probes|mac|dist/probes/memory-entry-probe dist/probes/skylight-client-probe dist/probes/freadlink-probe dist/probes/finder-services-probe|harness/probes|harness/probes/build.sh dist/probes
dyld-cache-probe|$cross|dist/dyld-cache-probe|scripts/build-dyld-probe.sh scripts/container/build-dyld-probe-inner.sh|scripts/build-dyld-probe.sh --force # $vm_dyld_pin in $vm_darling_pin
darling|none|dist/darling|dist/$vm_darling.tar.zst|rm -rf dist/darling && mkdir dist/darling && tar --zstd --no-same-permissions -xf dist/$vm_darling.tar.zst -C dist/darling ${vm_darling_files[*]}
EOF
    if [[ ${SUGARPLUM_HARNESS_SKYLIGHT_TRACE:-} == 1 ]]; then
        echo 'trace|mac|dist/macos-probe/libsugarplum-trace.dylib|harness/macos-probe|harness/macos-probe/build.sh'
    fi
}
vm_build_names() { vm_build_table | cut -d'|' -f1; }
# Sets name, tools, outputs, sources and command, which the caller declares, to NAME's row.
vm_build_row() {
    local row
    row=$(vm_build_table | grep "^$1|") || die "no build named $1"
    IFS='|' read -r name tools outputs sources command <<< "$row"
}

vm_sha() { shasum -a 256 | cut -d' ' -f1; }
# Two signatures of the given paths, of their content and of each file's last write. One line per group separated by `--`.
vm_sig() { python3 -I "$root/harness/tools/tree-sig.py" --paths "$root" "$@"; }

vm_clt=/Library/Developer/CommandLineTools
vm_mac_toolchain=$({ clang --version; $vm_clt/usr/bin/clang --version; cat $vm_clt/SDKs/MacOSX.sdk/SDKSettings.json; } 2>&1 | vm_sha)
vm_toolchain() { # TOOLCHAIN COMMAND
    # shellcheck disable=SC2086 # $1 can be a list of images
    {
        echo "$2"
        case $1 in
            none) ;;
            mac) echo "$vm_mac_toolchain" ;;
            # The layers, not the image id: `docker build` gives an unchanged image a new id.
            *) docker image inspect -f '{{.RootFS.Layers}}' $1 ;;
        esac
    } 2>&1 | vm_sha
}

# What the record of NAME would say now: one line each for its sources, toolchain and output.
vm_build_record() {
    local name tools outputs sources command record
    vm_build_row "$1"
    # shellcheck disable=SC2086 # lists of paths without spaces
    record="$(vm_sig $sources -- $outputs | cut -d' ' -f1 | paste -d' ' <(printf 'sources\noutput\n') -)
toolchain $(vm_toolchain "$tools" "$command")"
    [[ $(grep -Ec ' [0-9a-f]{64}$' <<< "$record") -eq 3 ]] || die "could not compute the signature of $name"
    printf '%s\n' "$record"
}

# Why NAME must be built, or nothing when it is current.
vm_build_state() {
    local now line
    if [[ ! -s target/vm-builds/$1 ]]; then echo 'no record of its build'; return 0; fi
    now=$(vm_build_record "$1") || exit 1
    while IFS= read -r line; do
        if ! grep -qxF "$line" "target/vm-builds/$1"; then echo "its ${line%% *} changed"; return 0; fi
    done <<< "$now"
}

vm_build() { # NAME
    local name tools outputs sources command before after path record
    vm_build_row "$1"
    mkdir -p target/vm-builds
    rm -f "target/vm-builds/$name"
    # shellcheck disable=SC2086
    before=$(vm_sig $sources) || die "could not read the sources of $name"
    bash -c "$command" < /dev/null || die "the build of $name failed: $command"
    for path in $outputs; do
        [[ -s $path ]] || die "the build of $name wrote no $path"
    done
    record=$(vm_build_record "$name") || exit 1
    # Last, so that it also covers the record.
    # shellcheck disable=SC2086
    after=$(vm_sig $sources) || die "could not read the sources of $name"
    if [[ $before != "$after" ]]; then
        log "the sources of $name were written to while it was built"
        return 0
    fi
    printf '%s\n' "$record" > "target/vm-builds/$name.new"
    mv -f "target/vm-builds/$name.new" "target/vm-builds/$name"
}

# Build what is not current, until a pass over all builds finds nothing to do.
vm_build_all() {
    local pass name reason built
    vm_check_darling
    for pass in 1 2 3 4; do
        built=0
        for name in $(vm_build_names); do
            reason=$(vm_build_state "$name") || exit 1
            [[ -n $reason ]] || continue
            log "building $name: $reason"
            vm_build "$name"
            built=1
        done
        if ((!built)); then return 0; fi
    done
    die 'the sources keep changing while they are built; run it again once they are at rest'
}

# ---------------------------------------------------------------- files
# "source|destination|mode" for every file, from the repository root to the VM's home directory. The mode `check` marks what
# the VM must already have, because vm-bootstrap.sh installs it (Darling).
vm_file_table() {
    local stage=sugarplum-work/stage probe=sugarplum-work/stage/dist/experiments/big-sur-cache o=dist/overlays f
    for f in harness/tests/sugarplum-vm-*.sh harness/tests/sugarplum-vm-*.py session/sugarplum-session.sh; do
        echo "$f|$stage/${f##*/}|700"
    done
    for f in harness/tests/sugarplum-vm-*.gdb config/cache-allowlists/*-images.txt; do echo "$f|$stage/${f##*/}|644"; done
    for f in sugarplum.desktop sugarplum-sddm.conf; do echo "session/sddm/$f|$stage/sddm/$f|644"; done
    echo "config/cache-allowlists/calculator-boundary-selection.txt|$probe/calculator-boundary-selection.txt|644"
    echo "$o/System/Library/CoreServices/SystemVersion.plist|$probe/overlays/System/Library/CoreServices/SystemVersion.plist|644"
    echo "dist/dyld-cache-probe|$probe/dyld-cache-probe|755"
    # What sugarplum-vm-prefix.sh refreshes every prefix from.
    for f in $(find $o/System $o/usr -type f ! -name .DS_Store | LC_ALL=C sort); do
        echo "$f|$stage/bootstrap/overlays/${f#"$o"/}|$(vm_file_mode "$f")"
    done
    echo "dist/mach-o/libsugarplum-layer-readback.dylib|$stage/bootstrap/overlays/usr/lib/libsugarplum-layer-readback.dylib|755"
    echo "$o/finder/libsystem_eligibility.dylib|$stage/bootstrap/finder-overlay/libsystem_eligibility.dylib|755"
    for f in $o/finder/libfinder-page-trace.dylib $o/usr/lib/libaqua-app-metadata-test.dylib dist/mach-o/sugarplum-mach-relay \
        dist/probes/{memory-entry-probe,skylight-client-probe,freadlink-probe,finder-services-probe}; do
        echo "$f|$stage/${f##*/}|755"
    done
    for f in dist/apple-lsd/lsd/* dist/apple-lsd/list/* dist/apple-lsd/db/* dist/apple-lsd/icons/*; do
        echo "$f|$stage/apple-lsd/${f##*/}|$(vm_file_mode "$f")"
    done
    if [[ ${SUGARPLUM_HARNESS_SKYLIGHT_TRACE:-} == 1 ]]; then
        echo "dist/macos-probe/libsugarplum-trace.dylib|$stage/libsugarplum-trace.dylib|755"
    fi
    if [[ -n $vm_override ]]; then
        echo "$vm_override|$vm_override_dest|755"
    else
        echo 'dist/windowserver/sugarplum-windowserver|sugarplum-work/bin/sugarplum-windowserver|755'
    fi
    echo "dist/darling/usr/local/libexec/darling/usr/sbin/iokitd|$stage/iokitd-patched|755"
    for f in "${vm_darling_files[@]}"; do echo "dist/darling/$f|/$f|check"; done
}
vm_file_mode() { if [[ -x $1 ]]; then echo 755; else echo 644; fi; }

# One `NOT THE CURRENT TREE: ...` line for each thing the VM would test that is known not to come from the working tree.
vm_not_current() {
    local built
    if [[ -n $vm_override ]]; then
        echo "NOT THE CURRENT TREE: the compositor is $vm_override (SUGARPLUM_HARNESS_WINDOWSERVER_BIN), sha256 $(vm_sha < "$vm_override")"
    fi
    built=$(sed -n 's/^commit: *//p' "dist/$vm_darling.manifest.txt" | head -1)
    if [[ $built != "$vm_darling_pin" ]]; then
        echo "NOT THE CURRENT TREE: Darling was built from ${built:-an unknown commit}, not from the pinned $vm_darling_pin (just build-darling, then just vm-bootstrap)"
    fi
}
# The same on stderr, where it stands out.
vm_say_not_current() {
    local line
    while IFS= read -r line; do
        if [[ -n $line ]]; then printf '\n*** %s ***\n\n' "$line" >&2; fi
    done <<< "$(vm_not_current)"
}

# Write the manifest of vm_file_table to OUT: comment lines, which sha256sum skips, then `sha256  destination` lines. The table
# itself goes to OUT.table.
vm_manifest() { # OUT
    local src dest mode srcs=() dests=() name
    vm_file_table > "$1.table"
    while IFS='|' read -r src dest mode; do
        [[ -s $src ]] || die "$src is missing or empty, so it cannot be staged"
        srcs+=("$src")
        dests+=("$dest")
    done < "$1.table"
    {
        echo "# commit $(git describe --always --dirty 2>/dev/null || echo unknown)"
        for name in "${vm_submodules[@]}"; do
            echo "# submodule $name $(git -C "$name" rev-parse HEAD)$([[ -z $(git -C "$name" status --porcelain) ]] || echo -dirty)"
        done
        echo "# submodule darling $vm_darling_pin"
        echo "# submodule darling-dyld $vm_dyld_pin"
        for name in $(vm_build_names); do
            echo "# build $name $(head -1 "target/vm-builds/$name" 2>/dev/null)"
        done
        vm_not_current | sed 's/^/# /'
        paste -d' ' <(shasum -a 256 -- "${srcs[@]}" | cut -c1-64) <(printf ' %s\n' "${dests[@]}")
    } > "$1"
    [[ $(grep -Ec '^[0-9a-f]{64}  [^ ]' "$1") -eq ${#srcs[@]} ]] || die 'could not hash the files to stage'
}

# The destinations in the manifest FILE whose file on the VM is missing or different, and the files in the overlay trees that
# are not in it, one per line. One ssh call.
vm_files_differ() {
    local out line askpass
    # shellcheck disable=SC2016 # the VM's shell expands these
    out=$("$here/vm-ssh.sh" 'cd && m=$(mktemp) && cat > "$m" || exit 1
        cmp -s "$m" sugarplum-work/stage/manifest.sha256 || echo "sugarplum-work/stage/manifest.sha256: FAILED"
        LC_ALL=C sha256sum --quiet -c "$m" 2>/dev/null
        # What the prefixes copy from: a file that is no longer built must go.
        find sugarplum-work/stage/bootstrap/overlays sugarplum-work/stage/bootstrap/finder-overlay -type f 2>/dev/null |
            while read -r f; do grep -q "  $f\$" "$m" || echo "$f: FAILED"; done
        if [ -x sugarplum-work/stage/vm-askpass.sh ]; then echo "askpass $(sha256sum < sugarplum-work/stage/vm-askpass.sh)"; else echo askpass; fi
        rm -f "$m"
        echo checked' < "$1") || true
    [[ $out == *checked ]] || die 'could not check the files on the VM (is it running? just vm-up)'
    askpass=$(vm_guest_askpass_content | vm_sha)
    while IFS= read -r line; do
        case $line in
            *': FAILED' | *': FAILED open or read') echo "${line%%: FAILED*}" ;;
            "askpass $askpass"*) ;;
            askpass*) echo sugarplum-work/stage/vm-askpass.sh ;;
        esac
    done <<< "$out"
}

vm_copy_files() { # MANIFEST DESTINATIONS
    local src dest mode tree=$1.files wanted=$'\n'$2$'\n'
    # shellcheck disable=SC2016 # the VM's shell expands HOME
    "$here/vm-ssh.sh" 'flock "$HOME/.sugarplum-workspace.lock" sh -s' < "$here/vm-migrate-workspace.sh" || die 'could not prepare the workspace on the VM'
    rm -rf "$tree"
    mkdir -p "$tree"
    while IFS='|' read -r src dest mode; do
        [[ $wanted == *$'\n'$dest$'\n'* ]] || continue
        log "staging ~/$dest"
        mkdir -p "$tree/${dest%/*}"
        cp "$src" "$tree/$dest" || die "could not read $src"
        chmod "$mode" "$tree/$dest"
    done < <(cat "$1.table"; echo "$1|sugarplum-work/stage/manifest.sha256|644")
    # shellcheck disable=SC2016 # the VM's shell expands these
    COPYFILE_DISABLE=1 tar --no-xattrs -C "$tree" -cf - . | "$here/vm-ssh.sh" 'set -e
        mkdir -p ~/sugarplum-work/stage
        new=$(mktemp -d ~/sugarplum-work/stage/.incoming.XXXXXX)
        trap "rm -rf \"$new\"" EXIT
        tar -xpf - -C "$new"
        cd "$new"
        find . -type f | while read -r f; do mkdir -p ~/"${f%/*}"; mv -f "$f" ~/"$f"; done
        cd
        find sugarplum-work/stage/bootstrap/overlays sugarplum-work/stage/bootstrap/finder-overlay -type f | while read -r f; do
            grep -q "  $f\$" sugarplum-work/stage/manifest.sha256 || { echo "removing ~/$f, which is not built any more"; rm -f "$f"; }
        done' || die 'could not copy the files to the VM'
    if [[ $wanted == *$'\n'sugarplum-work/stage/vm-askpass.sh$'\n'* ]]; then
        vm_write_guest_askpass sugarplum-work/stage/vm-askpass.sh || die 'could not write the askpass script on the VM'
    fi
    rm -rf "$tree"
}

# Copy what differs, and have the VM check it again. Sets VM_MANIFEST, the manifest's hash.
vm_stage_files() {
    local manifest=target/vm-stage/manifest.sha256 pass differ
    mkdir -p "${manifest%/*}"
    for pass in 1 2 3; do
        vm_manifest "$manifest"
        VM_MANIFEST=$(vm_sha < "$manifest")
        differ=$(vm_files_differ "$manifest") || exit 1
        if [[ -z $differ ]]; then
            log "the VM has the current files (manifest ${VM_MANIFEST:0:12})"
            return 0
        fi
        if grep -q '^/' <<< "$differ"; then
            die "the VM's Darling is not the one in dist/$vm_darling.tar.zst (just vm-bootstrap installs it): $(grep '^/' <<< "$differ" | paste -sd' ' -)"
        fi
        vm_copy_files "$manifest" "$differ"
    done
    die "these files still differ on the VM after copying them: $(paste -sd' ' - <<< "$differ")"
}

vm_make_current() {
    vm_load
    if [[ -n $vm_override && ! -s $vm_override ]]; then die "SUGARPLUM_HARNESS_WINDOWSERVER_BIN: there is no file $vm_override on this Mac"; fi
    vm_build_all
    vm_stage_files
    vm_say_not_current
}
