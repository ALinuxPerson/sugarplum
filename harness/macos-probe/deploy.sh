#!/bin/bash
# Copies the build in dist/macos-probe/ to ~/sugarplum-probe/ on the Big Sur reference VM and
# refreshes its ad-hoc signatures there. Refuses to target the Debian VM.
#   harness/macos-probe/deploy.sh [--vm bigsur]
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
project_root=$(cd "$here/../.." && pwd)
build=${SUGARPLUM_BUILD_PROBE_DIR:-"$project_root/dist/macos-probe"}
vm_dir="$project_root/harness/vm"

if [[ ${1:-} == --vm ]]; then
    vm=${2:-}
    shift 2
else
    vm=${SUGARPLUM_HARNESS_VM:-}
fi
[[ "$vm" == bigsur ]] || {
    echo "deploy.sh: the probe targets the Big Sur VM only; pass --vm bigsur or set SUGARPLUM_HARNESS_VM=bigsur" >&2
    exit 2
}
[[ -d "$build/SugarplumProbe.app" ]] || {
    echo "deploy.sh: $build missing; run harness/macos-probe/build.sh first" >&2
    exit 1
}

"$vm_dir/vm-ssh.sh" --vm bigsur 'rm -rf ~/sugarplum-probe/SugarplumProbe.app; mkdir -p ~/sugarplum-probe/logs'
"$vm_dir/vm-scp.sh" --vm bigsur -r "$build/SugarplumProbe.app" "$build/libsugarplum-trace.dylib" \
    "$build/probectl.py" "$build/launch.sh" "$build/tcc.sh" "$build/scenario.sh" "$build/ws-activation.d" "$build/ws-ordering.d" "$build/ws-mig.d" "$build/client-transactions.d" "$build/key-translate.d" "$build/reset.sh" "$build/common.sh" vm:sugarplum-probe/
"$vm_dir/vm-ssh.sh" --vm bigsur 'cd ~/sugarplum-probe && chmod +x launch.sh tcc.sh scenario.sh reset.sh probectl.py &&
    xattr -cr SugarplumProbe.app libsugarplum-trace.dylib &&
    codesign -f -s - --identifier org.sugarplum.probe SugarplumProbe.app &&
    codesign -f -s - libsugarplum-trace.dylib && ls -l'
