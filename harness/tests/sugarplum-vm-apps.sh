#!/usr/bin/env bash
# Shared TextEdit and Calculator image lists and launch for the native, Finder menus and Dock runners and the SDDM session.
# The caller supplies probe, work, sock, attempt_dir and the app_pids array, and launch_readback=1 for apps on Apple's SkyLight.
# SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1 inserts the Big Sur probe's tracer (libsugarplum-trace.dylib, built and
# staged by just vm-test) into the app; its JSONL lands in $attempt_dir/trace. The command line is
# unchanged without it. The tracer setup is shared with the Finder and Dock runners (sugarplum-vm-trace.sh).
# shellcheck disable=SC2154,SC2034
# shellcheck source=sugarplum-vm-os-log.sh
source "$stage/sugarplum-vm-os-log.sh"
# shellcheck source=sugarplum-vm-trace.sh
source "$stage/sugarplum-vm-trace.sh"
core=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$core:/usr/lib/libFosl_dynamic.dylib:$(paste -sd: "$probe/calculator-boundary-selection.txt")
calc=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:$selection
# readback_setup DIR: what an app on Apple's SkyLight gets, which is one the caller starts with launch_readback=1. It sets
#   readback_inserts  the pixel readback library, which must come after the crash tracer, and the library that lets HIToolbox
#                     read the keyboard layout
#   readback_env      the readback library's socket, and its log in DIR
# Both are empty without launch_readback=1.
readback_setup() {
    readback_inserts=
    readback_env=()
    [[ ${launch_readback:-} == 1 ]] || return 0
    readback_inserts=:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib
    readback_env=("SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot$sock" "SUGARPLUM_LAYER_READBACK_LOG_FILE=/Volumes/SystemRoot$1/layer-readback.log")
}
launch() {
    local name=$1 executable=$2 images=$3
    if [[ $executable != /System/Applications/* && $executable != /Volumes/SystemRoot/* ]]; then executable=/Volumes/SystemRoot$executable; fi
    shift 3
    local inserts=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib
    trace_setup "$attempt_dir/trace" || return 1
    readback_setup "$attempt_dir"
    inserts+=$trace_inserts$readback_inserts
    echo "START $name"
    timeout -k 3 300 darling shell /usr/bin/env \
        STUB_VERBOSE=1 "SUGARPLUM_LOG=info,sugarplum_skylight_ffi::stubs=debug${SUGARPLUM_HARNESS_APP_LOG:+,$SUGARPLUM_HARNESS_APP_LOG}" \
        DYLD_PRINT_LIBRARIES=1 "${os_log_env[@]}" \
        "SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
        "SUGARPLUM_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$attempt_dir/skylight.log" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        "DYLD_INSERT_LIBRARIES=$inserts" ${trace_env[@]+"${trace_env[@]}"} ${readback_env[@]+"${readback_env[@]}"} \
        "$executable" -NSWindowHostsLayersInWindowServer NO "$@" </dev/null > "$attempt_dir/app.log" 2>&1 &
    app_pids+=("$!")
}

# CoreServices clients in the SDDM session. The caller also supplies logs and dsmos_key. With launch_readback=1, which goes with
# $apple_skylight in the images, they are on Apple's SkyLight, as Dock and Finder are. SystemUIServer and ControlCenter are on
# our pinned one.
start_desktop_client() {
    local name=$1 images=$2 extra=$3
    shift 3
    # apple_skylight_image_line reads the loaded libraries.
    local diagnostics=(DYLD_PRINT_LIBRARIES=1) skylight_env
    readback_setup "$logs/$name"
    if [[ ${launch_readback:-} == 1 ]]; then
        local app_log=sugarplum_layer_readback=debug
        # Not debug for the bitmap module: it would write every frame of Dock's screen-sized window to a file.
        if [[ $name == Dock ]]; then app_log+=,sugarplum_layer_readback::bitmap=info; fi
        diagnostics+=("SUGARPLUM_LOG=info,${SUGARPLUM_HARNESS_APP_LOG:-$app_log}")
        skylight_env=("${readback_env[@]}")
    else
        diagnostics+=("SUGARPLUM_LOG=info,sugarplum_skylight_ffi::stubs=debug${SUGARPLUM_HARNESS_APP_LOG:+,$SUGARPLUM_HARNESS_APP_LOG}")
        skylight_env=(
            "SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock"
            "SUGARPLUM_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$logs/$name/skylight.log"
        )
    fi
    if [[ $name == ControlCenter ]]; then
        diagnostics+=(STUB_VERBOSE=1)
        local zone
        zone=$(realpath /etc/localtime 2>/dev/null || true)
        if [[ $zone == /usr/share/zoneinfo/* ]]; then
            diagnostics+=("TZ=${zone#/usr/share/zoneinfo/}")
        fi
    fi
    mkdir "$logs/$name"
    trace_setup "$logs/$name/trace" || return 1
    darling shell /usr/bin/env "${diagnostics[@]}" "${os_log_env[@]}" "${skylight_env[@]}" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib$extra$trace_inserts$readback_inserts" \
        ${trace_env[@]+"${trace_env[@]}"} \
        "DARLING_DSMOS_KEY=$dsmos_key" "/System/Library/CoreServices/$name.app/Contents/MacOS/$name" \
        -NSWindowHostsLayersInWindowServer NO -ApplePersistenceIgnoreState YES "$@" \
        </dev/null > "$logs/$name/app.log" 2>&1 &
    echo "$!" > "$logs/$name/host.pid"
}
