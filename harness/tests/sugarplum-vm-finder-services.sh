#!/usr/bin/env bash
# Check protected-page service prerequisites with the Finder prefix and cache list.
set -euo pipefail
umask 077
work=$HOME/sugarplum-work
stage=$work/stage
export DPREFIX=$work/prefix-finder-diag
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
aqua_prefix_ensure finder "$DPREFIX"
test -x "$stage/finder-services-probe"
images=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
images+=:$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")
images+=:$(paste -sd: "$stage/finder-images.txt")
stock=/usr/local/libexec/darling/usr/lib/dyld
before=$(stat -c %y "$stock")
log=$(mktemp "$work/logs/finder-services-$(date +%Y%m%d-%H%M%S).XXXXXX")
echo "LOG=$log"
cleanup() {
    rc=$?
    timeout -k 2 10 darling shutdown </dev/null >> "$log" 2>&1 || rc=1
    after=$(stat -c %y "$stock")
    echo "status=$rc Stock dyld mtime before=$before after=$after" | tee -a "$log"
    [[ $before == "$after" ]] || rc=1
    exit "$rc"
}
trap cleanup EXIT
timeout -k 3 25 darling shell uname -a </dev/null >> "$log" 2>&1
timeout -k 2 30 darling shell /usr/bin/env DYLD_SHARED_REGION=private \
    "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    "/Volumes/SystemRoot$stage/finder-services-probe" </dev/null >> "$log" 2>&1
grep '^service=' "$log"
