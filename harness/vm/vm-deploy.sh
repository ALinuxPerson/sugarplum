#!/usr/bin/env bash
# Builds the release binaries and deploys them to the VM's aqua4darling SDDM session (`just deploy`).
# Builds the compositor, SkyLight and overlays, stages the harness, then installs into ~/aqua4darling-work/bin and
# prefix-apple-desktop. Refuses while a session is running. Does not rebuild Darling, iokitd or dyld-cache-probe.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
# shellcheck disable=SC2016 # the remote shell expands these
idle='p=$(cat ~/aqua4darling-work/session/windowserver.pid 2>/dev/null) || exit 0
echo "An aqua4darling session is running or left a pid file (pid $p). Log out first." >&2
exit 1'
"$here/vm-ssh.sh" "$idle"

bash overlays/build-compat-overlays.sh
harness/shims/build-finder-compat.sh
bash scripts/build-windowserver.sh
"$here/vm-stage.sh"

"$here/vm-ssh.sh" 'mkdir -p ~/aqua4darling-work/bin ~/aqua4darling-work/stage/deploy'
"$here/vm-scp.sh" dist/windowserver/a4d-windowserver dist/overlays/usr/lib/libdarling_crash_trace.dylib \
    dist/overlays/finder/libsystem_eligibility.dylib vm:aqua4darling-work/stage/deploy/
# `install` creates the prefix on first use and puts SkyLight, the daemons and the shims in it.
# The desktop needs the Finder variant of libsystem_eligibility.
# shellcheck disable=SC2016 # the remote shell expands these
"$here/vm-ssh.sh" 'set -e
work=$HOME/aqua4darling-work
new=$work/stage/deploy
bash "$work/stage/aqua-vm-sddm-session.sh" install
prefix=$work/prefix-apple-desktop
install -m 0755 "$new/libdarling_crash_trace.dylib" "$prefix/usr/lib/"
install -m 0755 "$new/libsystem_eligibility.dylib" "$prefix/usr/lib/system/"
install -m 0755 "$new/a4d-windowserver" "$work/bin/a4d-windowserver.new"
mv -f "$work/bin/a4d-windowserver.new" "$work/bin/a4d-windowserver"
cd "$work"
sha256sum bin/a4d-windowserver prefix-apple-desktop/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight \
    prefix-apple-desktop/usr/lib/libdarling_crash_trace.dylib prefix-apple-desktop/usr/lib/system/libsystem_eligibility.dylib'
