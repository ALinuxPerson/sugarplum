#!/usr/bin/env bash
# Copies DARLING_DSMOS_KEY from the repo-root .env to ~/aqua4darling-work/secrets/dsmos-key on the VM (dir 0700, file 0600,
# no trailing newline). The key goes over stdin, never argv, and is never printed. aqua-vm-finder.sh reads it from there.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
key=$(sed -nE 's/^(export[[:space:]]+)?DARLING_DSMOS_KEY=(.*)$/\2/p' "$root/.env" | tail -n 1)
key=${key#[\"\']}
key=${key%[\"\']}
if [[ ${#key} -ne 64 ]]; then
    echo "DARLING_DSMOS_KEY in .env is missing or not 64 bytes" >&2
    exit 1
fi
# shellcheck disable=SC2016 # the remote shell expands these
printf %s "$key" | "$root/harness/vm/vm-ssh.sh" \
    'umask 077; d=$HOME/aqua4darling-work/secrets; mkdir -p "$d" && chmod 700 "$d" && cat > "$d/dsmos-key" && chmod 600 "$d/dsmos-key"'
echo "wrote 64 bytes to ~/aqua4darling-work/secrets/dsmos-key on the VM"
