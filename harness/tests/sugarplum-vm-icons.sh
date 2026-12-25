#!/usr/bin/env bash
# Wrap Big Sur's system IconServices jobs in the isolated Apple database copy.
set -euo pipefail
work=$HOME/sugarplum-work
[[ ( $DPREFIX == "$work/prefix-apple-icons" || $DPREFIX == "$work/prefix-apple-dock-launch" || $DPREFIX == "$work/prefix-apple-desktop" ) && ! -L $DPREFIX ]]
stage=$work/stage/apple-lsd
# The check of the icons mode reads debug-level messages of both services (sugarplum-vm-check-icons.sh). In the other
# prefixes they stay quiet unless SUGARPLUM_HARNESS_OS_LOG_DEBUG asks for them.
# shellcheck source=harness/tests/sugarplum-vm-os-log.sh
source "$work/stage/sugarplum-vm-os-log.sh"
icons_os_log_env=("${os_log_env[@]}")
if [[ $DPREFIX == "$work/prefix-apple-icons" ]]; then icons_os_log_env=(OS_ACTIVITY_MODE=debug); fi
install -m 0755 "$stage"/libapple-icons-{shim,cache}.dylib "$DPREFIX/usr/local/libexec/"
mkdir -p "$DPREFIX/var/db/aqua-icon-cache"
profiles=$DPREFIX/System/Library/Sandbox/Profiles
mkdir -p "$profiles"
install -m 0644 "$stage"/{system,com.apple.iconservicesagent,com.apple.iconservicesd}.sb "$profiles/"
for name in iconservicesagent iconservicesd; do
    exe=/System/Library/CoreServices/$name
    wrapper=/usr/local/libexec/$name.sh
    job=com.apple.iconservices.$name.plist
    install -m 0755 "$stage/$name" "$DPREFIX$exe"
    # Reuse the process manager's cache selection, without its XPC interposer and what follows it (its os_log switch).
    sed '/^export DYLD_INSERT_LIBRARIES=/,$d' "$1" > "$DPREFIX$wrapper"
    printf '%s\n' "${icons_os_log_env[@]/#/export }" >> "$DPREFIX$wrapper"
    cat >> "$DPREFIX$wrapper" <<'EOF'
export DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/local/libexec/libapple-icons-shim.dylib
if [[ $1 == /System/Library/CoreServices/iconservicesagent ]]; then
    export DYLD_INSERT_LIBRARIES=$DYLD_INSERT_LIBRARIES:/usr/local/libexec/libapple-icons-cache.dylib
    # Apple's libquarantine needs a Darwin kernel policy (ENOPOLICY on Darling).
    export DARLING_DYLD_CACHE_PROBE_IMAGE=${DARLING_DYLD_CACHE_PROBE_IMAGE//:\/usr\/lib\/system\/libquarantine.dylib/}
fi
echo "Starting $* pid=$$" >&2
exec "$@"
EOF
    rm -f "$DPREFIX/var/log/$name.stderr"
    python3 -I - "$stage/$job" "$DPREFIX/System/Library/LaunchDaemons/$job" "$wrapper" "$exe" <<'PY'
import plistlib, sys
from pathlib import Path
source, target, wrapper, exe = sys.argv[1:]
name = Path(exe).name
job = plistlib.loads(Path(source).read_bytes())
assert job["Label"] == "com.apple.iconservices." + name
assert job["ProgramArguments"][0] == exe and "Program" not in job
# The original store job did not reach the wrapper with _iconservices.
# Use the same Darling identity as lsd in this isolated experiment.
if name == "iconservicesd":
    assert job.pop("UserName") == "_iconservices"
else:
    # Register the user agent in Darling's system bootstrap under the VM user.
    assert job["ProgramArguments"] == [exe]
    job["UserName"] = "alp"
job["ProgramArguments"][:0] = ["/bin/bash", wrapper]
job["StandardOutPath"] = job["StandardErrorPath"] = "/var/log/" + name + ".stderr"
Path(target).write_bytes(plistlib.dumps(job))
PY
done
