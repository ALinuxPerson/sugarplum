#!/usr/bin/env bash
# Sourced by the runners of apps on Apple's own SkyLight (sugarplum-vm-native-events.sh): the images that select it, the
# report on a run and the verdict lines of sugarplum-vm-apple-skylight.py.
# The caller supplies $stage, $logs (with the compositor's windowserver.log and the relay's mach-relay.log), $DPREFIX and
# $relay_errlog (sugarplum-vm-relay.sh), and for the verdicts $apps (the app names, see sugarplum-vm-apple-skylight.py),
# $mode, $windows_up (1 once the windows the runner waits for are up) and $apple_skylight_expected_unhandled. $app_end says how
# the apps ended.
# shellcheck disable=SC2154,SC2034
# What an app adds to its image list to get Apple's SkyLight.
private=/System/Library/PrivateFrameworks
apple_skylight=$private/SkyLight.framework/Versions/A/SkyLight:$private/WatchdogClient.framework/Versions/A/WatchdogClient
# One greppable line for an app of the mode (sugarplum-vm-apple-skylight.py): is its window in the server's window list, on
# screen, drawn?
apple_skylight_window_line() { # WSLOG APP
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" window "$1" "$logs" --app "$2"
}
# Informational: how many wakeups, event fetches and records the server had for an app (no verdict reads it).
apple_skylight_events_line() { # WSLOG APP
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" events "$1" "$logs" --app "$2"
}
# Informational: the frames the server published from an app's Mach window backings (no verdict reads it).
apple_skylight_backing_line() { # WSLOG APP
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" backing "$1" "$logs" --app "$2"
}
# Informational: how long the app took to draw after each press (no verdict reads it). Only in the modes with one app, because
# the log does not say which process a click went to.
apple_skylight_latency_line() {
    local pid
    ((${#apps[@]} == 1)) || return 0
    pid=$(python3 -I "$stage/sugarplum-vm-apple-skylight.py" pid "$1" "$logs" --app "${apps[0]}")
    if [[ -z $pid ]]; then
        echo 'APPLE_SKYLIGHT_LATENCY none (no Mach connection logged)'
        return 0
    fi
    python3 -I "$stage/sugarplum-vm-input-latency.py" "$1" "$pid"
}
# The last line of the run: ok or degraded, and why. The menu steps of calculator are required if they were due: the window
# came up and the clicks are on.
apple_skylight_result_line() {
    local args=() name
    for name in "${apps[@]}"; do args+=(--app "$name"); done
    for name in "${apple_skylight_expected_unhandled[@]}"; do args+=(--expect-unhandled "$name"); done
    if [[ $windows_up != 1 ]]; then
        args+=(--startup-failed)
    elif [[ $mode == calculator && ${SUGARPLUM_HARNESS_CALCULATOR_CLICKS:-1} != 0 ]]; then
        args+=(--require-menus)
    fi
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" result "$1" "$logs" "${args[@]}"
}
# Remove the apps' saved window state, which AppKit restores at the next launch, from the prefix's home folder. Refuses a
# folder that is not inside $DPREFIX once links are followed. Call it while Darling is down.
apple_skylight_forget_windows() {
    local prefix saved
    [[ -n ${DPREFIX:-} ]] || { echo 'ERROR: DPREFIX is not set: not removing any saved window state' >&2; return 1; }
    prefix=$(cd -P -- "$DPREFIX" && pwd -P) || return 1
    saved="$prefix/Users/$(id -un)/Library/Saved Application State"
    [[ -d $saved ]] || return 0
    saved=$(cd -P -- "$saved" && pwd -P) || return 1
    if [[ $saved != "$prefix"/?* ]]; then
        echo "ERROR: $saved is not inside $prefix: not removing any saved window state" >&2
        return 1
    fi
    rm -rf -- "$saved/com.apple.calculator.savedState" "$saved/com.apple.TextEdit.savedState"
}
# The report on the apps, from the compositor's and the relay's logs and the apps' output (one directory for each start).
apple_skylight_report() {
    local report=$logs/apple-skylight-report.txt wslog=$logs/windowserver.log app name
    {
        echo "== connection"
        grep -E 'Mach (connection|application)' "$wslog" | head -5 || echo "(no Mach connection logged)"
        echo "== routines in first-use order: name id outcome count (answered=from state, stored=kept on the connection, provisional=stand-in, unhandled)"
        grep -oE 'mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+ outcome=[a-z]+' "$wslog" | awk '
            { key=$2" "$3" "$4; if (!(key in n)) order[++k]=key; n[key]++ }
            END { for (i=1;i<=k;i++) printf "  %s x%d\n", order[i] "", n[order[i]] }
            ' | sed -E 's/routine=//; s/id=//; s/outcome=//' || true
        grep -oE 'unhandled routine=[A-Za-z0-9_]+ id=[0-9]+' "$wslog" | sort -u | sed 's/^/  (first call) /' || true
        echo "== how the apps ended: ${app_end:-unknown}"
        for app in "$logs"/*-[0-9]*/app.log; do
            [[ -f $app ]] || continue
            echo "-- ${app#"$logs"/}: crash trace (anchored on [crash_trace] signal= and its frames)"
            grep -E '^\[crash_trace\] (signal=|rip=|pc |#[0-9]+:)' "$app" | head -40 || true
            echo "-- ${app#"$logs"/}: tail"
            tail -n 40 "$app"
        done
        echo "== which SkyLight the apps loaded (dyld image lines; ours must be absent from the prefix)"
        grep -E 'dyld: loaded:.*(SkyLight|WatchdogClient)' "$logs"/*-[0-9]*/app.log 2>/dev/null || echo "(no SkyLight/WatchdogClient dyld line in an app.log)"
        local sky=$DPREFIX/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
        ls -l "$sky/SkyLight" "$sky/SkyLightStock" 2>&1 || true
        echo "== where an app was stuck at the deadline (gdb sample taken before the kill, thread 1 is the main thread; raw frames"
        echo "   on the VM, symbolize them on the Mac with harness/tools/symbolize-frames.py <this report or stack.log>)"
        for dir in "$logs"/*-[0-9]*/; do
            [[ -f $dir/stack.log ]] || continue
            echo "-- $dir"
            awk '/^=== Thread /{n++} n==1' "$dir/stack.log" | head -60
            echo "-- thread states"
            cat "$dir/threads.log" 2>/dev/null || true
        done
        echo "== the compositor's window list at the deadline (aw-*.json: number, owner_pid, bounds, level, ordered_in, title)"
        for f in "$logs"/aw-*.json; do
            [[ -f $f ]] || continue
            echo "-- ${f##*/}"
            python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1]))
print("   %d windows, %d not ordered in, %d not on screen" % (d["count"], sum(not w["ordered_in"] for w in d["windows"]), sum(not w["onscreen"] for w in d["windows"])))
for w in d["windows"]:
    b=w["bounds"]; print("   #%d pid=%d conn=%#x level=%d %dx%d@%d,%d ordered_in=%s onscreen=%s tags=%s title=%r" % (w["number"],w["owner_pid"],w["connection"],w["level"],b["w"],b["h"],b["x"],b["y"],w["ordered_in"],w["onscreen"],w["tags"],w["title"]))' "$f" || true
        done
        echo "== presenter and frames (the readback library's connection and what it committed, per window)"
        grep -E 'presenter (attached|refused)|presenter message refused' "$wslog" | head -5 || echo "(no presenter attached)"
        grep -E 'SLSCreateLayerContext|SLSSetWindowLayerContext|presenter|frame presented' "$logs"/*-[0-9]*/layer-readback.log 2>/dev/null | head -8 || true
        grep -ohE 'frame presented wid=[0-9]+' "$logs"/*-[0-9]*/layer-readback.log 2>/dev/null | sort | uniq -c | sed 's/^/   frames: /' || true
        grep -c 'frame presented' "$logs"/*-[0-9]*/layer-readback.log 2>/dev/null | sed 's/^/   total frame lines (per log): /' || true
        echo "   screenshots: $(ls "$logs"/apple-skylight-*.png 2>/dev/null | tr '\n' ' ')"
        for name in "${apps[@]}"; do apple_skylight_window_line "$wslog" "$name"; done
        echo "== window life in the server log (created / released / disconnected, in order)"
        grep -E 'window (created|released)|client disconnected|Mach connection' "$wslog" | tail -n 30 || true
        echo "== display system state: how often and how answered (full = the state, unchanged = empty)"
        grep -oE 'display system state pid=[0-9]+ cached_seed=[0-9]+ seed=[0-9]+ answer=[a-z]+' "$wslog" | sed -E 's/ pid=[0-9]+//' | sort | uniq -c || true
        echo "== every client of the relay, by pid (the server's own view; names are from the connection lines and the deadline process list)"
        local pids pid procs
        procs=$(ls "$logs"/*-[0-9]*/failed-processes.txt 2>/dev/null | head -1 || true)
        pids=$(grep -oE 'mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+' "$wslog" | sed -E 's/.* pid=//' | sort -un)
        for pid in $pids; do
            echo "-- pid $pid: $(grep -E "Mach (connection|application).* pid=$pid( |\$)" "$wslog" | head -2 | tr '\n' ' ')"
            [[ -z $procs ]] || grep -E "^ *$pid " "$procs" | head -1 | sed 's/^/   process: /' || true
            grep -E "mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=$pid " "$wslog" | grep -oE 'routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+ outcome=[a-z]+' \
                | sed -E 's/ pid=[0-9]+//' | awk '{ k=$0; if (!(k in n)) o[++c]=k; n[k]++ } END { for (i=1;i<=c;i++) printf "   %s x%d\n", o[i], n[o[i]] }'
        done
        [[ -n $pids ]] || echo "(no Mach client sent a routine)"
        echo "== helper processes (a helper has no section of its own in the server log unless it is a relay client, above)"
        helper_section() {
            local name=$1 pattern=$2 log=$3
            echo "-- $name"
            if [[ -n $procs ]] && grep -Eq "$pattern" "$procs"; then
                echo "   running at the deadline: $(grep -E "$pattern" "$procs" | head -1)"
            elif [[ -n $procs ]]; then
                echo "   NOT running at the deadline"
            else
                echo "   (no deadline process list: the app started or ended without the failed-start sample)"
            fi
            if [[ -f $log ]]; then tail -n 25 "$log" | sed 's/^/   | /'; else echo "   (no log at $log)"; fi
        }
        helper_section launchservicesd '/CoreServices/launchservicesd|apple-launchservicesd' "$DPREFIX/var/log/apple-launchservicesd.stderr"
        helper_section 'RunningBoard (the empty RunningBoard library only; no sugarplum-runningboardd job)' 'sugarplum-runningboardd' "$DPREFIX/var/log/apple-runningboardd.stderr"
        helper_section 'lsd (not started by this runner)' '/usr/libexec/lsd' "$DPREFIX/var/log/apple-db.stderr"
        echo "-- launchservicesd lines the run copied: $(wc -l < "$logs/launchservicesd.log" 2>/dev/null || echo 0)"
        tail -n 20 "$logs/launchservicesd.log" 2>/dev/null || true
        echo "== last 30 relay lines"
        tail -n 30 "$logs/mach-relay.log" 2>/dev/null || echo "(no relay log)"
    } > "$report" 2>&1
    cat "$report"
}
# The host's Darling processes (pid, parent, state, command) at this moment: which helpers run and under which pid.
snapshot_processes() {
    ps -eo pid=,ppid=,stat=,args= | grep -E 'mldr|launchservicesd|runningboard|/lsd|sugarplum-mach-relay|darlingserver|launchd' | grep -v grep > "$1" || true
}
