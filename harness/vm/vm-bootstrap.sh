#!/usr/bin/env bash
# `just vm-bootstrap`: sets up a clean Debian 13 development VM (the Debian VM; see harness/vm/vm-env.sh) so that `just vm-test calculator` and
# `just deploy` work, from the user's own Big Sur 11.7.11 (20G1443) installer and the Darling archive in dist/.
#   harness/vm/vm-bootstrap.sh [--check] [--prefixes] [--installer PATH] [--rebuild]
#     --check        change nothing: print "ok" or "would: ..." per step and exit 1 if any step is pending
#     --prefixes     also assemble the session prefix (prefix-apple-desktop) now instead of on first use
#     --installer P  Big Sur installer (see harness/tools/ota-source.sh; default SUGARPLUM_HARNESS_INSTALLER, then InstallAssistant.pkg)
#     --rebuild      rebuild the Mac-side builds even when their outputs look current
# Rerunning is safe at any point. Every step decides "done" from the real result (file hashes, tree signatures,
# cache size and UUID, package and service state), never from a marker alone, and writes through a temporary name and a
# rename. A second run on a finished VM only checks. An interrupted run resumes at the first unfinished step.
# Steps: vm, darling, packages, seatd, autologin, media, builds, harness, inputs, prefixes. Mac side needs ipsw, xar, hdiutil, clang,
# python3, Docker (OrbStack) for the compositor and dyld probe, and `DARLING_DSMOS_KEY` in .env. The VM login must have sudo
# (the password is written to a generated askpass script on the VM). The flow is documented in harness/README.md ("Clean VM setup").
# shellcheck disable=SC2016 # remote commands are single-quoted on purpose: the VM shell expands them
set -Eeuo pipefail

if ((BASH_VERSINFO[0] < 4)); then
    echo "bash 4+ is required (this is $BASH_VERSION); run through 'just vm-bootstrap' inside the nix shell" >&2
    exit 1
fi

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
vm_load
cd "$root"

check_only=0 prefixes=0 rebuild=0 installer=
while (($#)); do
    case $1 in
        --check | --dry-run) check_only=1 ;;
        --prefixes) prefixes=1 ;;
        --rebuild) rebuild=1 ;;
        --installer) shift; installer=${1:?--installer needs a path} ;;
        -h | --help) echo "Usage: ${0##*/} [--check] [--prefixes] [--installer PATH] [--rebuild]  (see the header comment)"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

build=20G1443
archive_name=darling-24865bfc2675-x86_64-debian13
archive=$root/dist/$archive_name.tar.zst
cache_size=2449473536
cache_uuid=189a6052c4843fd580ef60e6747735c8
vm_packages=(seatd gdb python3 imagemagick x11-apps)
darling_prefix_in_archive=usr/local/libexec/darling
scratch=

log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die() { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }
ok() { printf '  ok: %s\n' "$*"; }
need() { printf '  would: %s\n' "$*"; missing=1; }
cleanup() { if [[ -n $scratch ]]; then rm -rf "$scratch"; fi; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
# shellcheck source=vm-trees.sh
. "$here/vm-trees.sh"
# True when any file under the given paths is newer than the output.
newer_than() { local out=$1; shift; [[ -n $(find "$@" -type f -newer "$out" -print -quit 2>/dev/null) ]]; }

# Temporary files live in dist/.vm-bootstrap.* and are removed on exit.
mkdir -p "$root/dist"
scratch=$(mktemp -d "$root/dist/.vm-bootstrap.XXXXXX")

# VM file hashes, fetched once per check: VMHASH[path relative to the VM home] = sha256 or MISSING.
declare -A VMHASH=()
load_vm_hashes() {
    local line path
    VMHASH=()
    for path in "$@"; do VMHASH[$path]=MISSING; done
    while read -r line path; do
        [[ -n $path ]] || continue
        VMHASH[$path]=$line
    done < <(vmx "cd ~ && for f in $(printf '%q ' "$@"); do if [ -s \"\$f\" ]; then sha256sum -- \"\$f\"; fi; done" || true)
}

# ---------------------------------------------------------------- vm
check_vm() {
    vmx true || die "cannot reach the $VM_NAME VM with harness/vm/vm-ssh.sh (127.0.0.1:$VM_PORT); is it running (harness/vm/vm-up.sh)?"
    ok "VM reachable: $(vmx 'echo "$(id -un)@$(hostname) $(. /etc/os-release; echo "$PRETTY_NAME") $(uname -m)"')"
}
do_vm() { :; }

# ---------------------------------------------------------------- darling
extract_archive_members() {
    [[ -f $archive ]] || die "$archive is missing; run scripts/cross-build-darling.sh"
    if [[ ! -d $scratch/darling ]]; then
        mkdir "$scratch/darling"
        tar --zstd -xf "$archive" -C "$scratch/darling" "$darling_prefix_in_archive/usr/lib/dyld" "$darling_prefix_in_archive/usr/sbin/iokitd"
    fi
}

check_darling() {
    missing=0
    extract_archive_members
    local want_dyld want_iokitd have
    want_dyld=$(sha "$scratch/darling/$darling_prefix_in_archive/usr/lib/dyld")
    want_iokitd=$(sha "$scratch/darling/$darling_prefix_in_archive/usr/sbin/iokitd")
    have=$(vmx 'command -v darling >/dev/null && cd /usr/local/libexec/darling && sha256sum usr/lib/dyld usr/sbin/iokitd' || true)
    if [[ $have == "$want_dyld  usr/lib/dyld"$'\n'"$want_iokitd  usr/sbin/iokitd" ]]; then
        ok "Darling from $archive_name is installed (dyld and iokitd hashes match)"
    else
        need "install Darling from $archive_name (VM files differ or are missing)"
    fi
    return "$missing"
}
ensure_askpass() {
    vmx 'mkdir -p ~/sugarplum-work/bootstrap/bin'
    vm_write_guest_askpass sugarplum-work/bootstrap/vm-askpass.sh
}
do_darling() {
    ensure_askpass
    local b=sugarplum-work/bootstrap
    vmx_loud "mkdir -p $b/scripts/lib $b/patches"
    # No TTY over ssh: a sudo wrapper on PATH answers the password prompt through SUDO_ASKPASS.
    printf '#!/bin/sh\nexec /usr/bin/sudo -A "$@"\n' > "$scratch/sudo"
    vmcp "$scratch/sudo" vm:$b/bin/sudo
    vmcp "$root/scripts/bootstrap-debian13.sh" vm:$b/scripts/
    vmcp "$root/scripts/lib/darling-patches.sh" vm:$b/scripts/lib/
    vmcp -r "$root/patches/darling" vm:$b/patches/
    vmcp "$root/dist/$archive_name.manifest.txt" "$root/dist/$archive_name.tar.zst.sha256" vm:$b/
    log 'copying the Darling archive (about 135 MB)'
    vmcp "$archive" vm:$b/$archive_name.tar.zst.part
    vmx_loud "cd $b && chmod 755 bin/sudo && mv -f $archive_name.tar.zst.part $archive_name.tar.zst"
    vmx_loud "cd ~/$b && PATH=\$HOME/$b/bin:\$PATH SUDO_ASKPASS=\$HOME/$b/vm-askpass.sh bash scripts/bootstrap-debian13.sh --from-tarball $archive_name.tar.zst"
}

# ---------------------------------------------------------------- packages, seatd
missing_packages() {
    vmx "for p in ${vm_packages[*]}; do dpkg-query -W -f='\${db:Status-Abbrev}' \$p 2>/dev/null | grep -q '^ii' || echo \$p; done" | tr '\n' ' '
}
check_packages() {
    missing=0
    local m
    m=$(missing_packages)
    if [[ -z ${m// /} ]]; then ok "VM packages installed: ${vm_packages[*]}"; else need "apt-get install $m"; fi
    return "$missing"
}
do_packages() {
    ensure_askpass
    vmx_loud "export SUDO_ASKPASS=\$HOME/sugarplum-work/bootstrap/vm-askpass.sh; sudo -A apt-get update && sudo -A apt-get install -y $(missing_packages)"
}
check_seatd() {
    missing=0
    local state
    state=$(vmx 'echo "$(systemctl is-active seatd 2>&1) $(systemctl is-enabled seatd 2>&1)"' || true)
    if [[ $state == 'active enabled' ]]; then ok 'seatd is active and enabled'; else need "enable and start seatd (now: ${state:-unknown})"; fi
    return "$missing"
}
do_seatd() {
    ensure_askpass
    vmx_loud 'SUDO_ASKPASS=$HOME/sugarplum-work/bootstrap/vm-askpass.sh sudo -A systemctl enable --now seatd'
}

# ---------------------------------------------------------------- media
check_media() {
    missing=0
    local line
    while IFS= read -r line; do
        case $line in *ok) ok "$line" ;; *) need "extract $line" ;; esac
    done < <("$root/harness/tools/extract-bootstrap-media.sh" --check || true)
    return "$missing"
}
do_media() { "$root/harness/tools/extract-bootstrap-media.sh" ${installer:+"$installer"}; }

# ---------------------------------------------------------------- builds
overlay_out=$root/dist/overlays/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight
# Each run of overlays/build-compat-overlays.sh installs the relay again, so its time is the build's. SkyLight is a pinned
# build (scripts/build-legacy-skylight.sh) and keeps its old time.
overlay_built=$root/dist/overlays/relay/sugarplum-mach-relay
overlay_sources=(overlays scripts/build-legacy-skylight.sh harness/tools/skylight-client-probe.c crates/layer-readback crates/mach-relay
    crates/skylight crates/sys crates/models crates/logging crates/protocol crates/mig Cargo.toml Cargo.lock)
finder_out=$root/dist/overlays/finder/libsystem_eligibility.dylib
probe_out=$root/dist/dyld-cache-probe
ws_out=$root/dist/windowserver/sugarplum-windowserver
build_stale() { # name output sources...
    local name=$1 out=$2
    shift 2
    if [[ ! -s $out ]]; then need "build $name ($out is missing)"
    elif ((rebuild)); then need "rebuild $name (--rebuild)"
    elif newer_than "$out" "$@"; then need "rebuild $name (sources changed)"
    else ok "$name is built and current"; fi
}
check_builds() {
    missing=0
    build_stale 'overlays' "$overlay_built" "${overlay_sources[@]}"
    [[ -s $overlay_out ]] || need 'build the pinned SkyLight (overlays/build-compat-overlays.sh)'
    [[ -s $root/dist/overlays/usr/lib/libaqua-app-metadata-test.dylib ]] || need 'build the metadata probe dylib (overlays/build-compat-overlays.sh)'
    build_stale 'Finder compatibility overlay' "$finder_out" overlays/src harness/shims/build-finder-compat.sh
    [[ -s $root/dist/overlays/finder/freadlink-probe && -s $root/dist/overlays/finder/finder-services-probe ]] || need 'build the Finder probes (harness/shims/build-finder-compat.sh)'
    build_stale 'dyld-cache-probe' "$probe_out" patches/dyld
    build_stale 'sugarplum-windowserver' "$ws_out" crates/windowserver crates/windowserver-base crates/windowserver-mach crates/mig crates/models crates/protocol crates/logging Cargo.toml Cargo.lock
    return "$missing"
}
do_builds() {
    local out
    if [[ ! -s $overlay_out || ! -s $overlay_built ]] || ((rebuild)) || newer_than "$overlay_built" "${overlay_sources[@]}" \
        || [[ ! -s $root/dist/overlays/usr/lib/libaqua-app-metadata-test.dylib ]]; then
        bash overlays/build-compat-overlays.sh
    fi
    if [[ ! -s $finder_out ]] || ((rebuild)) || newer_than "$finder_out" overlays/src harness/shims/build-finder-compat.sh \
        || [[ ! -s $root/dist/overlays/finder/freadlink-probe ]]; then
        harness/shims/build-finder-compat.sh
    fi
    if [[ ! -s $probe_out ]] || ((rebuild)) || newer_than "$probe_out" patches/dyld; then
        scripts/build-dyld-probe.sh --force
    fi
    if [[ ! -s $ws_out ]] || ((rebuild)) || newer_than "$ws_out" crates/windowserver crates/windowserver-base crates/windowserver-mach crates/mig crates/models crates/protocol crates/logging Cargo.toml Cargo.lock; then
        bash scripts/build-windowserver.sh
    fi
    out=$ws_out
    [[ -s $out ]] || die "$out was not produced"
}

# ---------------------------------------------------------------- harness (what vm-stage.sh copies)
harness_files() { # prints "src|dest" for every file vm-stage.sh copies verbatim
    local f
    for f in "$root"/harness/tests/sugarplum-vm-*.sh "$root"/harness/tests/sugarplum-vm-*.gdb "$root"/harness/tests/sugarplum-vm-*.py; do
        [[ -f $f ]] && echo "$f|sugarplum-work/stage/${f##*/}"
    done
    # vm-stage.sh generates this one from the VM password; compare against the same content.
    [[ -f $scratch/vm-askpass.sh ]] || (umask 077; vm_guest_askpass_content > "$scratch/vm-askpass.sh")
    echo "$scratch/vm-askpass.sh|sugarplum-work/stage/vm-askpass.sh"
    echo "$root/config/cache-allowlists/dock-images.txt|sugarplum-work/stage/dock-images.txt"
    echo "$root/harness/session/sugarplum-session.sh|sugarplum-work/stage/sugarplum-session.sh"
    echo "$root/harness/session/sddm/sugarplum.desktop|sugarplum-work/stage/sddm/sugarplum.desktop"
    echo "$root/harness/session/sddm/sugarplum-sddm.conf|sugarplum-work/stage/sddm/sugarplum-sddm.conf"
}
lsd_artifacts=(launchservicesd RunningBoard SkyLight libapple-lsd-shim.dylib libapple-dock-prefs-shim.dylib sugarplum-runningboardd)
db_artifacts=(lsd apple-db-query libapple-db-shim.dylib com.apple.lsd.plist)
icon_artifacts=(libapple-icons-shim.dylib libapple-icons-cache.dylib system.sb com.apple.iconservicesagent.sb com.apple.iconservicesd.sb
    iconservicesagent iconservicesd com.apple.iconservices.iconservicesagent.plist com.apple.iconservices.iconservicesd.plist)

# SDDM autologin into KDE Plasma for the VM user, so a rebooted VM is ready for the DRM runners. The file is rendered from
# harness/session/sddm/sugarplum-autologin.conf; comment lines are not compared, so an equivalent hand-written file passes.
autologin_dst=/etc/sddm.conf.d/autologin.conf
autologin_conf() { sed "s/@VM_USER@/$VM_USER/" "$root/harness/session/sddm/sugarplum-autologin.conf"; }
check_autologin() {
    missing=0
    local have
    have=$(vmx "sed '/^#/d' $autologin_dst" || true)
    if [[ $have == "$(autologin_conf | sed '/^#/d')" ]]; then ok "$autologin_dst logs $VM_USER into Plasma"; else need "install $autologin_dst (autologin of $VM_USER into Plasma; takes effect at the next boot)"; fi
    return "$missing"
}
do_autologin() {
    ensure_askpass
    vmx 'mkdir -p ~/sugarplum-work/stage/sddm'
    autologin_conf | vmx_in 'cat > ~/sugarplum-work/stage/sddm/autologin.conf'
    vmx_loud "export SUDO_ASKPASS=\$HOME/sugarplum-work/bootstrap/vm-askpass.sh; sudo -A install -d -o root -g root -m 0755 /etc/sddm.conf.d && sudo -A install -o root -g root -m 0644 ~/sugarplum-work/stage/sddm/autologin.conf $autologin_dst"
}
check_harness() {
    missing=0
    local pair src dest paths=() a bad=0 stale=0
    declare -A want=()
    while IFS='|' read -r src dest; do paths+=("$dest"); want[$dest]=$src; done < <(harness_files)
    for a in "${lsd_artifacts[@]}" "${db_artifacts[@]}" apple-lsd-list "${icon_artifacts[@]}"; do paths+=("sugarplum-work/stage/apple-lsd/$a"); done
    load_vm_hashes "${paths[@]}"
    for dest in "${!want[@]}"; do
        pair=${VMHASH[$dest]}
        if [[ $pair != "$(sha "${want[$dest]}")" ]]; then stale=$((stale + 1)); fi
    done
    if ((stale)); then need "copy the harness scripts ($stale differ or are missing): harness/vm/vm-stage.sh"; else ok 'VM-side harness scripts match the repository'; fi
    for a in "${lsd_artifacts[@]}"; do
        [[ ${VMHASH[sugarplum-work/stage/apple-lsd/$a]} != MISSING ]] || bad=1
    done
    if [[ -s $overlay_out && ${VMHASH[sugarplum-work/stage/apple-lsd/SkyLight]} != "$(sha "$overlay_out")" ]]; then bad=1; fi
    if ((bad)); then need 'build and stage the process manager artifacts (harness/shims/build-apple-lsd.sh via vm-stage.sh)'; else ok 'launchservicesd, RunningBoard, SkyLight and shims are staged'; fi
    bad=0
    for a in "${db_artifacts[@]}"; do [[ ${VMHASH[sugarplum-work/stage/apple-lsd/$a]} != MISSING ]] || bad=1; done
    if ((bad)); then need 'stage the database daemon (harness/shims/build-apple-db.sh)'; else ok 'Big Sur lsd and its shims are staged'; fi
    bad=0
    for a in "${icon_artifacts[@]}"; do [[ ${VMHASH[sugarplum-work/stage/apple-lsd/$a]} != MISSING ]] || bad=1; done
    if ((bad)); then need 'stage the IconServices jobs (harness/shims/build-apple-icons.sh)'; else ok 'IconServices jobs are staged'; fi
    if [[ ${VMHASH[sugarplum-work/stage/apple-lsd/apple-lsd-list]} == MISSING ]]; then need 'stage apple-lsd-list (harness/shims/build-apple-lsd-list.sh)'; else ok 'apple-lsd-list is staged'; fi
    return "$missing"
}
stage_script_present() { # a VM file exists
    [[ $(vmx "test -s ~/sugarplum-work/stage/apple-lsd/$1 && echo yes" || true) == yes ]]
}
do_harness() {
    local a bad=0
    harness/vm/vm-stage.sh
    for a in "${db_artifacts[@]}"; do stage_script_present "$a" || bad=1; done
    if ((bad)); then harness/shims/build-apple-db.sh "media/lsd-probe/out/${build}__MacOS"; fi
    bad=0
    for a in "${icon_artifacts[@]}"; do stage_script_present "$a" || bad=1; done
    if ((bad)); then harness/shims/build-apple-icons.sh "media/icons/out/${build}__MacOS"; fi
    stage_script_present apple-lsd-list || harness/shims/build-apple-lsd-list.sh
}

# ---------------------------------------------------------------- inputs: files, trees, cache, key
file_table() { # "src|dest|mode"; call extract_archive_members first
    local d=$scratch/darling/$darling_prefix_in_archive
    local w=sugarplum-work probe=sugarplum-work/stage/dist/experiments/big-sur-cache
    cat <<EOF
$root/dist/dyld-cache-probe|$probe/dyld-cache-probe|755
$root/config/cache-allowlists/calculator-boundary-selection.txt|$probe/calculator-boundary-selection.txt|644
$root/dist/overlays/System/Library/CoreServices/SystemVersion.plist|$probe/overlays/System/Library/CoreServices/SystemVersion.plist|644
$root/config/cache-allowlists/finder-images.txt|$w/stage/finder-images.txt|644
$root/dist/overlays/finder/freadlink-probe|$w/stage/freadlink-probe|755
$root/dist/overlays/finder/finder-services-probe|$w/stage/finder-services-probe|755
$root/dist/overlays/usr/lib/libaqua-app-metadata-test.dylib|$w/stage/libaqua-app-metadata-test.dylib|755
$d/usr/sbin/iokitd|$w/stage/iokitd-patched|755
$root/dist/windowserver/sugarplum-windowserver|$w/bin/sugarplum-windowserver|755
EOF
}

# Trees: "name|source directory|VM destination". The bootstrap trees are the inputs of sugarplum-vm-prefix.sh.
prepare_trees() {
    if [[ -d $scratch/trees ]]; then return 0; fi
    local core=media/$build/root/System/Library/CoreServices
    mkdir -p "$scratch/trees/core"
    overlay_trees_prepare "$scratch/trees"
    clone "$core/Finder.app" "$core/Dock.app" "$scratch/trees/core/"
}
tree_table() { # call prepare_trees first
    local w=sugarplum-work
    echo "ui|$root/media/$build/ui-resources/${build}__MacOS|$w/stage/bootstrap/ui"
    overlay_tree_table "$scratch/trees"
    cat <<EOF
core|$scratch/trees/core|$w/stage/bootstrap/core
finder-icons|$root/media/$build/finder-icons/${build}__MacOS|$w/stage/bootstrap/finder-icons
calculator|$root/media/$build/root/System/Applications/Calculator.app|$w/stage/media/$build/root/System/Applications/Calculator.app
textedit|$root/media/$build/root/System/Applications/TextEdit.app|$w/stage/textedit/TextEdit.app
EOF
}

dsmos_key_sha() {
    local key
    key=$(sed -nE 's/^(export[[:space:]]+)?DARLING_DSMOS_KEY=(.*)$/\2/p' "$root/.env" 2>/dev/null | tail -n 1)
    key=${key#[\"\']}
    key=${key%[\"\']}
    if [[ ${#key} -ne 64 ]]; then return 1; fi
    printf %s "$key" | shasum -a 256 | cut -d' ' -f1
}

inputs_ready() { # the builds and media steps produced everything the inputs step stages
    [[ -s $overlay_out && -s $ws_out && -s $probe_out && -s $finder_out && -d media/$build/finder-icons/${build}__MacOS && -d media/$build/ui-resources/${build}__MacOS && -s media/$build/dyld/dyld_shared_cache_x86_64 ]]
}
check_inputs() {
    missing=0
    if ! inputs_ready; then need 'stage the inputs after the media and builds steps'; return 1; fi
    extract_archive_members
    prepare_trees
    local src dest mode name tree sig want have stale=0 paths=() line
    declare -A srcs=()
    while IFS='|' read -r src dest mode; do paths+=("$dest"); srcs[$dest]=$src; done < <(file_table)
    paths+=(sugarplum-work/secrets/dsmos-key)
    load_vm_hashes "${paths[@]}"
    for dest in "${!srcs[@]}"; do
        src=${srcs[$dest]}
        if [[ ! -s $src ]]; then need "build $src first (the builds step)"
        elif [[ ${VMHASH[$dest]} == "$(sha "$src")" ]]; then ok "VM $dest"
        else need "copy ${src#"$root"/} to ~/$dest"; fi
    done
    while IFS='|' read -r name tree dest; do
        want=$(tree_sig "$tree")
        have=$(vm_tree_sig "$dest")
        sig=$(vmx "cat ~/$dest.sig" || true)
        if [[ $have == "$want" && $sig == "$want" ]]; then ok "tree $name (~/$dest, signature ${want:0:12})"
        else need "stage tree $name to ~/$dest (VM signature ${have:0:12}, expected ${want:0:12})"; stale=1; fi
    done < <(tree_table)
    line=$(vmx 'f=~/sugarplum-work/media/dyld/dyld_shared_cache_x86_64; [ -f "$f" ] && echo "$(stat -c %s "$f") $(od -An -tx1 -j88 -N16 "$f" | tr -d " \n")"' || true)
    if [[ $line == "$cache_size $cache_uuid" ]]; then ok "dyld shared cache on the VM (size $cache_size, UUID matches)"
    else need "copy the 2.4 GB dyld shared cache to ~/sugarplum-work/media/dyld (VM has: ${line:-nothing})"; fi
    if want=$(dsmos_key_sha); then
        if [[ ${VMHASH[sugarplum-work/secrets/dsmos-key]} == "$want" ]]; then ok 'DSMOS key staged'; else need 'stage the DSMOS key (harness/vm/vm-stage-dsmos-key.sh)'; fi
    else
        need 'stage the DSMOS key; DARLING_DSMOS_KEY (64 bytes) is missing from .env, add it first'
    fi
    return "$missing"
}

stage_file() { # src dest mode
    vmx "mkdir -p \$(dirname ~/$2)"
    vmcp "$1" "vm:$2.new"
    vmx "chmod $3 ~/$2.new && mv -f ~/$2.new ~/$2"
}
do_inputs() {
    local src dest mode name tree line want
    extract_archive_members
    prepare_trees
    while IFS='|' read -r src dest mode; do
        [[ -s $src ]] || die "$src is missing; run the builds step"
        load_vm_hashes "$dest"
        if [[ ${VMHASH[$dest]} != "$(sha "$src")" ]]; then log "staging ~/$dest"; stage_file "$src" "$dest" "$mode"; fi
    done < <(file_table)
    while IFS='|' read -r name tree dest; do
        if [[ ! -d $tree ]]; then die "$tree is missing; run the media step"; fi
        stage_tree "$name" "$tree" "$dest"
    done < <(tree_table)
    line=$(vmx 'f=~/sugarplum-work/media/dyld/dyld_shared_cache_x86_64; [ -f "$f" ] && echo "$(stat -c %s "$f") $(od -An -tx1 -j88 -N16 "$f" | tr -d " \n")"' || true)
    if [[ $line != "$cache_size $cache_uuid" ]]; then
        local mac=media/$build/dyld/dyld_shared_cache_x86_64
        [[ $(/usr/bin/stat -f %z "$mac") == "$cache_size" && $(xxd -s 88 -l 16 -p "$mac") == "$cache_uuid" ]] || die "$mac is not the pinned cache (size or UUID differs)"
        log 'copying the dyld shared cache (2.4 GB)'
        vmx 'mkdir -p ~/sugarplum-work/media/dyld'
        vmcp "$mac" vm:sugarplum-work/media/dyld/dyld_shared_cache_x86_64.part
        line=$(vmx 'f=~/sugarplum-work/media/dyld/dyld_shared_cache_x86_64.part; echo "$(stat -c %s "$f") $(od -An -tx1 -j88 -N16 "$f" | tr -d " \n")"')
        [[ $line == "$cache_size $cache_uuid" ]] || die "the copied cache has size/UUID '$line'"
        vmx 'cd ~/sugarplum-work/media/dyld && mv -f dyld_shared_cache_x86_64.part dyld_shared_cache_x86_64'
    fi
    want=$(dsmos_key_sha) || die 'DARLING_DSMOS_KEY (64 bytes) is missing from .env'
    load_vm_hashes sugarplum-work/secrets/dsmos-key
    if [[ ${VMHASH[sugarplum-work/secrets/dsmos-key]} != "$want" ]]; then harness/vm/vm-stage-dsmos-key.sh; fi
}

# ---------------------------------------------------------------- prefixes (opt-in)
session_prefix=sugarplum-work/prefix-apple-desktop
check_prefixes() {
    missing=0
    if ((!prefixes)); then ok 'skipped (assemble the session prefix on first use, or pass --prefixes)'; return 0; fi
    local state
    state=$(vmx "bash ~/sugarplum-work/stage/sugarplum-vm-prefix.sh check finder ~/$session_prefix" || true)
    if [[ $state == ok ]]; then ok "$session_prefix is assembled and current"; else need "assemble ~/$session_prefix with the finder layer (now: ${state:-unknown})"; fi
    return "$missing"
}
do_prefixes() { vmx_loud "bash ~/sugarplum-work/stage/sugarplum-vm-prefix.sh ensure finder ~/$session_prefix"; }

# ---------------------------------------------------------------- main
steps=(vm darling packages seatd autologin media builds harness inputs prefixes)
pending=()
missing=0
for step in "${steps[@]}"; do
    echo "== $step"
    if "check_$step"; then continue; fi
    if ((check_only)); then pending+=("$step"); continue; fi
    "do_$step"
    echo "-- $step: re-checking"
    "check_$step" || die "step $step is not complete after running it"
done
echo
if ((${#pending[@]})); then
    echo "check: pending steps: ${pending[*]}"
    exit 1
fi
if ((check_only)); then echo 'check: everything is done; a normal run would change nothing'; exit 0; fi
cat <<'EOF'
VM setup is complete. Next, the controls (each assembles its own prefix on first use):
  just vm-test calculator
  just vm-test paired
  just deploy
EOF
