#!/usr/bin/env bash
# Runs iosurface-service-probe three times and prints the iokitd host PID and start time
# after each run, to show whether iokitd restarts. Runs on the VM from ~/sugarplum-work/stage.
work=~/sugarplum-work; probe=$work/stage/dist/experiments/big-sur-cache
sel=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices:$(paste -sd: $probe/calculator-boundary-selection.txt)
export DPREFIX=$work/prefix-calculator-vm
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "${stage:-$work/stage}/sugarplum-vm-prefix.sh"
aqua_prefix_ensure base "$DPREFIX"
iok() { ps -eo pid=,comm=,lstart=,args= | awk '$2 == "mldr" && index($0, "/iokitd") {print $1, $3, $4, $5, $6}'; }
timeout -k 3 25 darling shell true; sleep 2; echo "before: $(iok)"
for i in 1 2 3; do
  timeout -k 3 60 darling shell /usr/bin/env DYLD_SHARED_REGION=private DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld DARLING_DYLD_CACHE_PROBE_IMAGE=$sel OBJC_DISABLE_PREOPTIMIZATION=YES /Volumes/SystemRoot$work/stage/iosurface-service-probe 2 200 2>&1 | grep -E "IOSurfaceRoot\) service|reserve" | tr '\n' ' '
  sleep 2; echo; echo "after run $i: $(iok)"
done
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1
