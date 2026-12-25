#!/usr/bin/env bash
# Shared persistent tile and RunningBoard child environment. Source before prefix boot.
# The apps RunningBoard starts are on our pinned SkyLight. With rbs_apple_skylight=1 they are on Apple's: the caller then has
# sugarplum-vm-apple-skylight.sh sourced and the Mach relay running, and Calculator's logs are in $logs/calculator.
# shellcheck disable=SC2154
prefs=$DPREFIX/Users/alp/Library/Preferences
mkdir -p "$prefs"
python3 -I - "$prefs/com.apple.dock.plist" "${SUGARPLUM_HARNESS_DOCK_SWEEP:-}" <<'PY'
import plistlib, sys
plist = {
    "persistent-apps": [
        {
            "tile-data": {
                "file-data": {
                    "_CFURLString": "/System/Applications/Calculator.app",
                    "_CFURLStringType": 0,
                },
                "file-label": "Calculator",
                "bundle-identifier": "com.apple.calculator",
            },
            "tile-type": "file-tile",
        }
    ],
    "persistent-others": [],
    "show-recents": False,
    "mod-count": 1,
    "version": 1,
}
if sys.argv[2]:
    plist |= {"magnification": True, "tilesize": 48, "largesize": 96}
with open(sys.argv[1], "wb") as f:
    plistlib.dump(plist, f)
PY
mkdir -p "$DPREFIX/var/db"
rbs_images="/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices:/usr/lib/libFosl_dynamic.dylib:$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")"
rbs_inserts=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib
if [[ ${rbs_apple_skylight:-} == 1 ]]; then
    # As launch() does it in sugarplum-vm-apps.sh with launch_readback=1.
    mkdir -p "$logs/calculator"
    rbs_images+=:$apple_skylight
    rbs_inserts+=:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib
    rbs_skylight_env=(
        "SUGARPLUM_LOG=info,${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug}"
        "SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot$sock"
        "SUGARPLUM_LAYER_READBACK_LOG_FILE=/Volumes/SystemRoot$logs/calculator/layer-readback.log"
        "SUGARPLUM_RBS_CHILD_LOG=/Volumes/SystemRoot$logs/calculator/app.log"
        DYLD_PRINT_LIBRARIES=1 # for apple_skylight_image_line
    )
else
    rbs_skylight_env=(
        "SUGARPLUM_LOG=info,sugarplum_skylight_ffi::stubs=debug"
        "SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock"
        "SUGARPLUM_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$logs/rbs-child-skylight.log"
        "SUGARPLUM_RBS_CHILD_LOG=/Volumes/SystemRoot$logs/rbs-child.log"
    )
fi
cat > "$DPREFIX/var/db/sugarplum-runningboard.env" <<EOF
HOME=/Users/alp
USER=alp
LOGNAME=alp
PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
STUB_VERBOSE=1
$(printf '%s\n' "${rbs_skylight_env[@]}")
DYLD_SHARED_REGION=private
DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld
DARLING_DYLD_CACHE_PROBE_IMAGE=$rbs_images
OBJC_DISABLE_PREOPTIMIZATION=YES
DYLD_INSERT_LIBRARIES=$rbs_inserts
EOF
# shellcheck source=sugarplum-vm-os-log.sh
source "$stage/sugarplum-vm-os-log.sh"
if ((${#os_log_env[@]})); then printf '%s\n' "${os_log_env[@]}" >> "$DPREFIX/var/db/sugarplum-runningboard.env"; fi
chmod 644 "$DPREFIX/var/db/sugarplum-runningboard.env"
