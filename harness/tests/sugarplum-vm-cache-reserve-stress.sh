#!/usr/bin/env bash
# sugarplum-vm-cache-reserve-stress.sh - counts how often dyld fails to reserve the private Big Sur
# shared cache region. Inside one `darling shell`, it starts /bin/echo COUNT times with
# DYLD_SHARED_REGION=private, so every start goes through mldr and dyld's cache reservation
# without loading anything from the cache. Run on the VM:
#   bash ~/sugarplum-work/stage/sugarplum-vm-cache-reserve-stress.sh [COUNT] [LABEL]
# Writes the raw output to ~/sugarplum-work/logs/cache-reserve-<LABEL>-<time>.log and prints
# the attempt, reservation, and failure counts plus the stock dyld mtime before and after.
set -Eeuo pipefail
count=${1:-200}
label=${2:-run}
work=$HOME/sugarplum-work
export DPREFIX=${DPREFIX:-$work/prefix-calculator-vm}
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "${stage:-$work/stage}/sugarplum-vm-prefix.sh"
aqua_prefix_ensure base "$DPREFIX"
stock=/usr/local/libexec/darling/usr/lib/dyld
log=$work/logs/cache-reserve-$label-$(date +%Y%m%d-%H%M%S).log
mkdir -p "$work/logs"
prior=$(stat -c '%y' "$stock")
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
echo "mldr sha256: $(sha256sum /usr/local/libexec/darling/usr/libexec/darling/mldr | cut -d' ' -f1)" | tee "$log"
# shellcheck disable=SC2016 # expanded inside Darling's bash
timeout -k 5 1800 darling shell /bin/bash -c '
    for ((i = 1; i <= '"$count"'; i++)); do
        echo "ITER $i"
        /usr/bin/env DYLD_SHARED_REGION=private \
            DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot'"$work"'/media/dyld \
            DARLING_DYLD_CACHE_PROBE_IMAGE=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit \
            /bin/echo ok 2>&1 || echo "EXIT $?"
    done' </dev/null >> "$log" 2>&1 || echo "darling shell exited with $?" | tee -a "$log"
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
after=$(stat -c '%y' "$stock")
printf 'attempts=%s reserving=%s failed=%s ok=%s\n' \
    "$(grep -c '^ITER ' "$log" || true)" \
    "$(grep -c 'cache probe: reserving' "$log" || true)" \
    "$(grep -c '^dyld: dyld cache load error: could not reserve' "$log" || true)" \
    "$(grep -cx 'ok' "$log" || true)" | tee -a "$log"
printf 'Stock dyld mtime before=%s after=%s\n' "$prior" "$after" | tee -a "$log"
echo "log: $log"
