#!/usr/bin/env bash
# Runs iosurface-service-probe (4 rounds, 1.5 s apart) under the Big Sur cache in the isolated
# prefix, retrying the dyld cache reservation failure. Runs on the VM from ~/aqua4darling-work/stage.
set -uo pipefail
work=$HOME/aqua4darling-work; stage=$work/stage; probe=$stage/dist/experiments/big-sur-cache
export DPREFIX=$work/prefix-calculator-vm
out=$work/logs/iosurface-service-$(date +%Y%m%d-%H%M%S).log
selection=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices:$(paste -sd: "$probe/calculator-boundary-selection.txt")
stock=/usr/local/libexec/darling/usr/lib/dyld; prior=$(stat -c '%y' "$stock")
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
timeout -k 3 25 darling shell uname -a </dev/null >> "$out" 2>&1
iok() { ps -eo pid=,args= | awk '/mldr/ && /iokitd/ {print $1}' | tr '\n' ' '; }
for attempt in 1 2 3 4 5; do
  echo "ATTEMPT=$attempt iokitd=[$(iok)]" >> "$out"
  timeout -k 3 60 darling shell /usr/bin/env DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$selection" OBJC_DISABLE_PREOPTIMIZATION=YES \
    "/Volumes/SystemRoot$stage/iosurface-service-probe" 4 1500 </dev/null >> "$out" 2>&1
  echo "EXIT=$? iokitd=[$(iok)]" >> "$out"
  grep -q 'could not reserve' "$out" && ! grep -q 'aqua-iosurface-service.*done' "$out" && { sed -i 's/could not reserve/could-not-reserve(retried)/' "$out"; continue; }
  break
done
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
{ pgrep -a Xephyr || echo NO_XEPHYR; echo "dyld mtime before=$prior after=$(stat -c '%y' "$stock")"; } >> "$out"
echo "$out"; grep -E 'ATTEMPT|EXIT|aqua-iosurface-service|NO_XEPHYR|mtime' "$out"
