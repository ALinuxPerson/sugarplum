#!/bin/bash
# Mac side: runs scenario.sh in the Big Sur reference VM and brings the output back. The normal way to run scenarios.
#
#   harness/macos-probe/remote-scenario.sh [--name NAME] [scenario.sh options] SCENARIO...
#
# 1. harness/vm/vm-input.sh --vm bigsur unlock (a no-op when the screen is not locked).
# 2. ssh into the guest and run ~/sugarplum-probe/scenario.sh --out ~/sugarplum-probe/scenarios/<NAME or time> with the
#    given options. The sudo password (SUGARPLUM_HARNESS_BIGSUR_VM_PASSWORD from the environment or .env) goes over
#    ssh's stdin into a `read`, not onto any command line. When scenario.sh exits 3 (screen locked, from reset.sh) it
#    unlocks and retries once.
# 3. scp -r the output directory to logs/vm/bigsur/scenarios-<date>/<NAME>/ (also after a failure) and print that path.
# Exit status: scenario.sh's (or the unlock's). Deploy the probe first (harness/macos-probe/deploy.sh --vm bigsur).
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
project_root=$(cd "$here/../.." && pwd)
vmdir="$project_root/harness/vm"
name=""
if [[ ${1:-} == --name ]]; then
    name=${2:?--name needs a value}
    shift 2
fi
[[ $# -gt 0 ]] || { echo "usage: remote-scenario.sh [--name NAME] [scenario.sh options] SCENARIO..." >&2; exit 2; }
name=${name:-$(date +%Y%m%d-%H%M%S)}
[[ $name =~ ^[A-Za-z0-9._-]+$ ]] || { echo "remote-scenario.sh: --name may only contain letters, digits, . _ -" >&2; exit 2; }

here_vm=$vmdir
# shellcheck disable=SC1091
here=$here_vm . "$vmdir/vm-env.sh"
vm_select bigsur
vm_load
password=$VM_PASSWORD

quoted=""
for a in "$@"; do quoted+=" $(printf '%q' "$a")"; done
remote_out="sugarplum-probe/scenarios/$name"
# the password arrives on stdin (first line); stdin is then closed for the scenario's own processes
remote_cmd="bash -c 'IFS= read -r SUGARPLUM_HARNESS_SUDO_PASSWORD; export SUGARPLUM_HARNESS_SUDO_PASSWORD; exec </dev/null; cd ~/sugarplum-probe && ./scenario.sh --out \"\$HOME/$remote_out\" \"\$@\"' _$quoted"

run_remote() { printf '%s\n' "$password" | "$vmdir/vm-ssh.sh" --vm bigsur "$remote_cmd"; }

echo "remote-scenario.sh: unlock"
"$vmdir/vm-input.sh" --vm bigsur unlock
rc=0
run_remote || rc=$?
if [[ $rc -eq 3 ]]; then
    echo "remote-scenario.sh: the screen was locked; unlocking and retrying once"
    "$vmdir/vm-input.sh" --vm bigsur unlock
    rc=0
    run_remote || rc=$?
fi

dest="$project_root/logs/vm/bigsur/scenarios-$(date +%Y%m%d)"
mkdir -p "$dest"
echo "remote-scenario.sh: copying the output"
if "$vmdir/vm-scp.sh" --vm bigsur -r "vm:$remote_out" "$dest/"; then
    echo "remote-scenario.sh: output in $dest/$name"
else
    echo "remote-scenario.sh: could not copy vm:$remote_out" >&2
    [[ $rc -ne 0 ]] || rc=1
fi
exit "$rc"
