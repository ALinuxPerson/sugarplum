#!/usr/bin/env bash
# Shared TextEdit and Calculator image lists and launch for the native and Finder menus runners.
# The caller supplies probe, work, event_path, sock, attempt_dir and the app_pids array.
# shellcheck disable=SC2154,SC2034
core=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$core:/usr/lib/libFosl_dynamic.dylib:$(paste -sd: "$probe/calculator-boundary-selection.txt")
calc=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:$selection
launch() {
    local name=$1 executable=$2 images=$3
    if [[ $executable != /System/Applications/* && $executable != /Volumes/SystemRoot/* ]]; then executable=/Volumes/SystemRoot$executable; fi
    shift 3
    echo "START $name"
    timeout -k 3 300 darling shell /usr/bin/env \
        "A4D_SKYLIGHT_APPLE_LSD=${A4D_SKYLIGHT_APPLE_LSD:-0}" STUB_VERBOSE=1 A4D_SKYLIGHT_STUB_VERBOSE=1 A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1 DYLD_PRINT_LIBRARIES=1 "A4D_SKYLIGHT_EVENT_PATH=$event_path" \
        "A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
        "A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$attempt_dir/skylight.log" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib \
        "$executable" -NSWindowHostsLayersInWindowServer NO "$@" </dev/null > "$attempt_dir/app.log" 2>&1 &
    app_pids+=("$!")
}
