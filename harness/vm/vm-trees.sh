#!/usr/bin/env bash
# Sourced by vm-current.sh: ssh and scp wrappers, and stage_tree, which vm-bootstrap.sh uses to put a Big Sur media tree on the
# Debian VM under a content signature (harness/tools/tree-sig.py). Needs $here (harness/vm), $root (the repository), log and
# die, and vm-env.sh sourced with the VM selected. Sets no shell options.
# stage_tree compares the VM's signature with the source's and copies only when they differ. It writes the signature to
# DEST.sig, which sugarplum-vm-prefix.sh reads for a prefix's stamp.
# shellcheck disable=SC2154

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
