#!/usr/bin/env bash
# Copies DARLING_DSMOS_KEY from the repo-root .env to ~/sugarplum-work/secrets/dsmos-key on the VM (dir 0700, file 0600,
# no trailing newline, written to a temporary name and renamed). The key goes over stdin, never argv, and is never printed. sugarplum-vm-finder.sh reads it from there.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
here=$root/harness/vm
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
key=$(sed -nE 's/^(export[[:space:]]+)?DARLING_DSMOS_KEY=(.*)$/\2/p' "$root/.env" | tail -n 1)
key=${key#[\"\']}
key=${key%[\"\']}
if [[ ${#key} -ne 64 ]]; then
    echo "DARLING_DSMOS_KEY in .env is missing or not 64 bytes" >&2
    exit 1
fi
# shellcheck disable=SC2016 # the remote shell expands HOME
"$root/harness/vm/vm-ssh.sh" 'flock "$HOME/.sugarplum-workspace.lock" sh -s' < "$root/harness/vm/vm-migrate-workspace.sh"
# shellcheck disable=SC2016 # the remote shell expands these
printf %s "$key" | "$root/harness/vm/vm-ssh.sh" \
    'umask 077; d=$HOME/sugarplum-work/secrets; mkdir -p "$d" && chmod 700 "$d" && cat > "$d/dsmos-key.new" && chmod 600 "$d/dsmos-key.new" && mv -f "$d/dsmos-key.new" "$d/dsmos-key"'
echo "wrote 64 bytes to ~/sugarplum-work/secrets/dsmos-key on the VM"
