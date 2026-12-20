#!/usr/bin/env bash
# Builds the release binaries and deploys them to the VM's sugarplum SDDM session (`just deploy`).
# Builds the compositor, SkyLight and overlays, stages the harness, then installs into ~/sugarplum-work/bin and
# prefix-apple-desktop. Refuses while a session is running. Does not rebuild Darling, iokitd or dyld-cache-probe.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
root=$(cd "$here/../.." && pwd)
cd "$root"
# shellcheck disable=SC2016 # the remote shell expands these
idle='for work in ~/sugarplum-work ~/aqua4darling-work; do
    p=$(cat "$work/session/windowserver.pid" 2>/dev/null) || continue
    echo "A Sugarplum session is running or left a pid file (pid $p). Log out first." >&2
    exit 1
done'
"$here/vm-ssh.sh" "$idle"

bash overlays/build-compat-overlays.sh
harness/shims/build-finder-compat.sh
bash scripts/build-windowserver.sh
"$here/vm-stage.sh"

"$here/vm-ssh.sh" 'mkdir -p ~/sugarplum-work/bin ~/sugarplum-work/stage/deploy'
"$here/vm-scp.sh" dist/windowserver/sugarplum-windowserver dist/overlays/usr/lib/libdarling_crash_trace.dylib \
    dist/overlays/finder/libsystem_eligibility.dylib vm:sugarplum-work/stage/deploy/
# `install` creates the prefix on first use and puts SkyLight, the daemons and the shims in it.
# The desktop needs the Finder variant of libsystem_eligibility.
# shellcheck disable=SC2016 # the remote shell expands these
"$here/vm-ssh.sh" 'set -e
work=$HOME/sugarplum-work
new=$work/stage/deploy
bash "$work/stage/sugarplum-vm-sddm-session.sh" install
prefix=$work/prefix-apple-desktop
install -m 0755 "$new/libdarling_crash_trace.dylib" "$prefix/usr/lib/"
install -m 0755 "$new/libsystem_eligibility.dylib" "$prefix/usr/lib/system/"
install -m 0755 "$new/sugarplum-windowserver" "$work/bin/sugarplum-windowserver.new"
mv -f "$work/bin/sugarplum-windowserver.new" "$work/bin/sugarplum-windowserver"
cd "$work"
sha256sum bin/sugarplum-windowserver prefix-apple-desktop/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight \
    prefix-apple-desktop/usr/lib/libdarling_crash_trace.dylib prefix-apple-desktop/usr/lib/system/libsystem_eligibility.dylib'
