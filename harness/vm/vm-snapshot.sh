#!/usr/bin/env bash
# Lists, creates or restores the internal qcow2 snapshots of the selected development VM (which must be off).
#   harness/vm/vm-snapshot.sh [--vm debian|bigsur] list
#   harness/vm/vm-snapshot.sh [--vm debian|bigsur] create NAME [DESCRIPTION]
#   harness/vm/vm-snapshot.sh [--vm debian|bigsur] restore NAME
# create runs `qemu-img snapshot -c NAME` on the disk (refusing a name that exists) and saves Firmware/NVRAM.fd and
# Firmware/EFI.img (when present), start.sh, vm.conf and a README.txt with DESCRIPTION in $VM_DIR/Snapshots/NAME/.
# Uses SUGARPLUM_HARNESS_QEMU_IMG (fallback: qemu-img on PATH). restore runs `qemu-img snapshot -a NAME` on the disk, and if
# $VM_DIR/Snapshots/NAME/ exists also copies its NVRAM.fd and EFI.img into Firmware/ (keeping the destination's mode, even
# when read-only). Its start.sh and vm.conf are only compared with the current ones, never copied.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
action=${1:-}
vm_load_dir
case $VM_NAME in
    debian) disk=$VM_DIR/disk.qcow2 ;;
    bigsur) disk=$VM_DIR/Disks/System.qcow2 ;;
esac
[[ -f $disk ]] || vm_die "$disk does not exist"
if vm_is_running; then vm_die "the $VM_NAME VM is running; stop it first (vm-down.sh)"; fi
qi=$(vm_env_get SUGARPLUM_HARNESS_QEMU_IMG)
qi=${qi:-qemu-img}
command -v "$qi" >/dev/null 2>&1 || [[ -x $qi ]] || vm_die "qemu-img not found; set SUGARPLUM_HARNESS_QEMU_IMG"

restore_file() { # restore_file SRC DEST: copy over DEST keeping DEST's mode
    local src=$1 dest=$2 mode
    [[ -f $src ]] || { echo "  skip $src (missing)"; return 0; }
    if [[ -e $dest ]]; then
        mode=$(stat -f %Lp "$dest")
        chmod u+w "$dest"
    else
        mode=$(stat -f %Lp "$src")
        mkdir -p "$(dirname "$dest")"
    fi
    cp -p "$src" "$dest"
    chmod "$mode" "$dest"
    echo "  restored ${dest#"$VM_DIR"/}"
}

case $action in
    list) "$qi" snapshot -l "$disk" ;;
    create)
        name=${2:?usage: vm-snapshot.sh [--vm NAME] create NAME [DESCRIPTION]}
        [[ $name =~ ^[A-Za-z0-9._-]+$ ]] || vm_die "snapshot name may only use letters, digits and ._-"
        dir=$VM_DIR/Snapshots/$name
        if "$qi" snapshot -l "$disk" | awk 'NR > 2 { print $2 }' | grep -qxF "$name"; then
            vm_die "snapshot '$name' already exists in ${disk#"$VM_DIR"/}"
        fi
        [[ ! -e $dir ]] || vm_die "$dir already exists"
        "$qi" snapshot -c "$name" "$disk"
        echo "disk snapshot '$name' created"
        mkdir -p "$dir"
        for f in Firmware/NVRAM.fd Firmware/EFI.img start.sh vm.conf; do
            [[ -f $VM_DIR/$f ]] || continue
            cp -p "$VM_DIR/$f" "$dir/"
            echo "  saved $f"
        done
        {
            echo "Snapshot $name ($(date '+%Y-%m-%d %H:%M %Z')), VM powered off."
            [[ -z ${3:-} ]] || echo "State: $3"
            echo "Disk: internal qcow2 snapshot \"$name\" in ${disk#"$VM_DIR"/}."
            echo "Restore (VM off) from the sugarplum repo: harness/vm/vm-snapshot.sh --vm $VM_NAME restore $name"
        } >"$dir/README.txt"
        ;;
    restore)
        name=${2:?usage: vm-snapshot.sh [--vm NAME] restore NAME}
        "$qi" snapshot -a "$name" "$disk"
        echo "disk restored to snapshot '$name'"
        dir=$VM_DIR/Snapshots/$name
        if [[ -d $dir ]]; then
            restore_file "$dir/NVRAM.fd" "$VM_DIR/Firmware/NVRAM.fd"
            restore_file "$dir/EFI.img" "$VM_DIR/Firmware/EFI.img"
            for f in start.sh vm.conf; do
                [[ -f $dir/$f ]] || continue
                if cmp -s "$dir/$f" "$VM_DIR/$f"; then echo "  $f: same as the snapshot's"; else echo "  $f: DIFFERS from the snapshot's copy (not changed; compare with diff \"$dir/$f\" \"$VM_DIR/$f\")"; fi
            done
        else
            echo "no Snapshots/$name folder; firmware files untouched"
        fi
        ;;
    *) vm_die 'usage: vm-snapshot.sh [--vm NAME] list | create NAME [DESCRIPTION] | restore NAME' ;;
esac
