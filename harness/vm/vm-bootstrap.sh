#!/usr/bin/env bash
# `just vm-bootstrap`: sets up a clean Debian 13 development VM (the Debian VM; see harness/vm/vm-env.sh) so that `just vm-test calculator` and
# `just deploy` work, from the user's own Big Sur 11.7.11 (20G1443) installer and the Darling archive in dist/.
#   harness/vm/vm-bootstrap.sh [--check] [--prefixes] [--installer PATH] [--rebuild]
#     --check        change nothing: print "ok" or "would: ..." per step and exit 1 if any step is pending
#     --prefixes     also assemble the session prefix (prefix-apple-desktop) now instead of on first use
#     --installer P  Big Sur installer (see harness/tools/ota-source.sh; default SUGARPLUM_HARNESS_INSTALLER, then InstallAssistant.pkg)
#     --rebuild      rebuild the Mac-side builds even when they are current
# Rerunning is safe at any point. Every step decides "done" from the real result (file hashes, tree signatures,
# cache size and UUID, package and service state), never from a marker alone, and writes through a temporary name and a
# rename. A second run on a finished VM only checks. An interrupted run resumes at the first unfinished step.
# Steps: vm, darling, packages, seatd, autologin, media, builds, files, inputs, prefixes. builds and files are what every
# `just vm-test` does too (vm-current.sh). Mac side needs ipsw, xar, hdiutil, clang,
# python3, Docker (OrbStack) for the compositor and dyld probe, and `DARLING_DSMOS_KEY` in .env. The VM login must have sudo
# (the password is written to a generated askpass script on the VM). The flow is documented in harness/README.md ("Clean VM setup").
# shellcheck disable=SC2016 # remote commands are single-quoted on purpose: the VM shell expands them
set -Eeuo pipefail

if ((BASH_VERSINFO[0] < 4)); then
    echo "bash 4+ is required (this is $BASH_VERSION); run through 'just vm-bootstrap' inside the nix shell" >&2
    exit 1
fi

here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
vm_load
unset SUGARPLUM_HARNESS_WINDOWSERVER_BIN SUGARPLUM_HARNESS_SKYLIGHT_TRACE # a setup installs the current tree
# shellcheck source=vm-current.sh
. "$here/vm-current.sh"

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
archive_name=$vm_darling
archive=$root/dist/$archive_name.tar.zst
cache_size=2449473536
cache_uuid=189a6052c4843fd580ef60e6747735c8
vm_packages=(seatd gdb python3 imagemagick x11-apps)
scratch=

ok() { printf '  ok: %s\n' "$*"; }
need() { printf '  would: %s\n' "$*"; missing=1; }
cleanup() { if [[ -n $scratch ]]; then rm -rf "$scratch"; fi; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Temporary files live in dist/.vm-bootstrap.* and are removed on exit.
mkdir -p "$root/dist"
scratch=$(mktemp -d "$root/dist/.vm-bootstrap.XXXXXX")

# ---------------------------------------------------------------- vm
check_vm() {
    vmx true || die "cannot reach the $VM_NAME VM with harness/vm/vm-ssh.sh (127.0.0.1:$VM_PORT); is it running (harness/vm/vm-up.sh)?"
    ok "VM reachable: $(vmx 'echo "$(id -un)@$(hostname) $(. /etc/os-release; echo "$PRETTY_NAME") $(uname -m)"')"
}
do_vm() { :; }

# ---------------------------------------------------------------- darling
check_darling() {
    missing=0
    [[ -f $archive ]] || die "$archive is missing; run scripts/cross-build-darling.sh"
    if [[ -n $(vm_build_state darling) ]]; then vm_build darling; fi
    local want f
    want=$(for f in "${vm_darling_files[@]}"; do echo "$(vm_sha < "dist/darling/$f")  /$f"; done)
    if [[ $(vmx "command -v darling >/dev/null && sha256sum ${vm_darling_files[*]/#//}" || true) == "$want" ]]; then
        ok "Darling from $archive_name is installed (its loader, server and dyld match)"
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
check_builds() {
    missing=0
    local name reason
    for name in $(vm_build_names); do
        reason=$(vm_build_state "$name")
        if ((rebuild)); then reason=--rebuild; fi
        if [[ -n $reason ]]; then need "build $name ($reason)"; else ok "$name is built and current"; fi
    done
    return "$missing"
}
do_builds() {
    if ((rebuild)); then rm -rf target/vm-builds; fi
    rebuild=0
    vm_build_all
}

# ---------------------------------------------------------------- autologin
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

# ---------------------------------------------------------------- files (vm_file_table)
check_files() {
    missing=0
    local name dest differ
    for name in $(vm_build_names); do
        if [[ -n $(vm_build_state "$name") ]]; then need 'stage the files after the builds step'; return 1; fi
    done
    mkdir -p target/vm-stage
    vm_manifest target/vm-stage/manifest.sha256
    differ=$(vm_files_differ target/vm-stage/manifest.sha256) || exit 1
    for dest in $differ; do need "stage ~/$dest"; done
    if [[ -z $differ ]]; then ok 'the scripts and binaries on the VM are the current ones'; fi
    return "$missing"
}
do_files() { vm_stage_files; }

# ---------------------------------------------------------------- inputs: Big Sur trees, cache, key
# Trees: "name|source directory|VM destination". The bootstrap trees are the inputs of sugarplum-vm-prefix.sh.
prepare_trees() {
    if [[ -d $scratch/trees ]]; then return 0; fi
    local core=media/$build/root/System/Library/CoreServices
    mkdir -p "$scratch/trees/core"
    clone "$core/Finder.app" "$core/Dock.app" "$scratch/trees/core/"
}
tree_table() { # call prepare_trees first
    local w=sugarplum-work
    cat <<EOF
ui|$root/media/$build/ui-resources/${build}__MacOS|$w/stage/bootstrap/ui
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

inputs_ready() { # the media step produced everything the inputs step stages
    [[ -d media/$build/finder-icons/${build}__MacOS && -d media/$build/ui-resources/${build}__MacOS && -s media/$build/dyld/dyld_shared_cache_x86_64 ]]
}
vm_key_sha() { vmx 'sha256sum < ~/sugarplum-work/secrets/dsmos-key | cut -d" " -f1' || true; }
check_inputs() {
    missing=0
    if ! inputs_ready; then need 'stage the inputs after the media step'; return 1; fi
    prepare_trees
    local name tree dest sig want have line
    while IFS='|' read -r name tree dest; do
        want=$(tree_sig "$tree")
        have=$(vm_tree_sig "$dest")
        sig=$(vmx "cat ~/$dest.sig" || true)
        if [[ $have == "$want" && $sig == "$want" ]]; then ok "tree $name (~/$dest, signature ${want:0:12})"
        else need "stage tree $name to ~/$dest (VM signature ${have:0:12}, expected ${want:0:12})"; fi
    done < <(tree_table)
    line=$(vmx 'f=~/sugarplum-work/media/dyld/dyld_shared_cache_x86_64; [ -f "$f" ] && echo "$(stat -c %s "$f") $(od -An -tx1 -j88 -N16 "$f" | tr -d " \n")"' || true)
    if [[ $line == "$cache_size $cache_uuid" ]]; then ok "dyld shared cache on the VM (size $cache_size, UUID matches)"
    else need "copy the 2.4 GB dyld shared cache to ~/sugarplum-work/media/dyld (VM has: ${line:-nothing})"; fi
    if want=$(dsmos_key_sha); then
        if [[ $(vm_key_sha) == "$want" ]]; then ok 'DSMOS key staged'; else need 'stage the DSMOS key (harness/vm/vm-stage-dsmos-key.sh)'; fi
    else
        need 'stage the DSMOS key; DARLING_DSMOS_KEY (64 bytes) is missing from .env, add it first'
    fi
    return "$missing"
}

do_inputs() {
    local name tree dest line want
    prepare_trees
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
    if [[ $(vm_key_sha) != "$want" ]]; then harness/vm/vm-stage-dsmos-key.sh; fi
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
steps=(vm darling packages seatd autologin media builds files inputs prefixes)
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
