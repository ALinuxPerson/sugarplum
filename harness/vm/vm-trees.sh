#!/usr/bin/env bash
# Sourced by vm-bootstrap.sh and vm-stage.sh: the Mac-side helpers that put a directory tree on the Debian VM under a
# content signature (harness/tools/tree-sig.py), and the overlay trees that sugarplum-vm-prefix.sh refreshes every
# prefix's SkyLight, crash tracer, metadata probe and eligibility dylibs from. Needs $here (harness/vm) and $root
# (the repository) set, and vm-env.sh sourced with the VM selected. Sets no shell options.
# shellcheck disable=SC2154
#   overlays        <- dist/overlays/System + dist/overlays/usr          -> ~/sugarplum-work/stage/bootstrap/overlays
#   finder-overlay  <- dist/overlays/finder/libsystem_eligibility.dylib  -> ~/sugarplum-work/stage/bootstrap/finder-overlay
# stage_tree compares the VM's signature with the source's and copies only when they differ, so restaging unchanged
# overlays costs two ssh calls per tree and no copy.

# vmx never reads the caller's stdin (inside `while read` loops ssh would eat it); vmx_in forwards stdin.
vmx() { "$here/vm-ssh.sh" "$@" 2>/dev/null </dev/null; }
vmx_in() { "$here/vm-ssh.sh" "$@" 2>/dev/null; }
vmx_loud() { "$here/vm-ssh.sh" "$@"; }
vmcp() { "$here/vm-scp.sh" "$@"; }
clone() { cp -cR "$@" 2>/dev/null || cp -R "$@"; }
tree_sig() { python3 -I "$root/harness/tools/tree-sig.py" "$1"; }
# Remote signature of a directory under the VM home, computed by the same script (sent over stdin).
vm_tree_sig() { vmx_in "python3 -I - $(printf %q "$1")" < "$root/harness/tools/tree-sig.py" || true; }

stage_tree() { # name tree dest
    local name=$1 tree=$2 dest=$3 want have
    want=$(tree_sig "$tree")
    have=$(vm_tree_sig "$dest")
    if [[ $have != "$want" ]]; then
        log "staging tree $name to ~/$dest"
        vmx "rm -rf ~/$dest.new && mkdir -p ~/$dest.new"
        COPYFILE_DISABLE=1 tar -C "$tree" -cf - . | vmx_loud "tar -xpf - -C ~/$dest.new"
        have=$(vm_tree_sig "$dest.new")
        [[ $have == "$want" ]] || die "tree $name arrived with signature ${have:0:12}, expected ${want:0:12}"
        vmx "rm -rf ~/$dest.old; if [ -e ~/$dest ]; then mv ~/$dest ~/$dest.old; fi; mv ~/$dest.new ~/$dest; rm -rf ~/$dest.old"
    fi
    printf '%s\n' "$want" | vmx_in "cat > ~/$dest.sig.new && mv -f ~/$dest.sig.new ~/$dest.sig"
}

# Copy the built overlays into DIR, in the shape the VM trees have.
overlay_trees_prepare() { # dir
    mkdir -p "$1/overlays" "$1/finder-overlay"
    clone "$root/dist/overlays/System" "$root/dist/overlays/usr" "$1/overlays/"
    clone "$root/dist/overlays/finder/libsystem_eligibility.dylib" "$1/finder-overlay/"
}
# "name|source directory|VM destination" for each overlay tree prepared in DIR.
overlay_tree_table() { # dir
    echo "overlays|$1/overlays|sugarplum-work/stage/bootstrap/overlays"
    echo "finder-overlay|$1/finder-overlay|sugarplum-work/stage/bootstrap/finder-overlay"
}
# Whether the overlay build outputs the trees are made of exist.
overlay_trees_built() {
    [[ -d $root/dist/overlays/System && -d $root/dist/overlays/usr && -s $root/dist/overlays/finder/libsystem_eligibility.dylib ]]
}
