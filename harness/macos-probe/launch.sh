#!/bin/bash
# Runs in the Big Sur guest. Launches an app (path to .app, path to a Mach-O, or bundle id) inside
# the logged-in user's GUI session and prints its pid, optionally with libsugarplum-trace.dylib
# inserted (DYLD_INSERT_LIBRARIES). A process started from an SSH session has no WindowServer
# connection, so the app is started with `launchctl asuser <uid> sudo -u <user>`; that needs root,
# so sudo reads the password from SUGARPLUM_HARNESS_SUDO_PASSWORD when set (else it prompts).
#
#   launch.sh [--trace] [--relaunch] [--direct] [--backtrace N] [--filter fn,fn] [--skip fn,fn]
#             [--max-calls N] [--trace-dir DIR] [--env NAME=VALUE]... APP [-- app args...]
#   launch.sh --launchd LABEL [--settle SECONDS] [--backtrace N] [--filter ..] [--skip ..]
#             [--max-calls N] [--trace-dir DIR]
#
# Without --trace/--env a .app is started through LaunchServices (`open`), so the app is its own
# TCC "responsible process" (a process exec'd from an SSH session is attributed to
# sshd-keygen-wrapper, and its TCC grants are not honoured). --trace/--env/--direct exec the
# binary instead, which is what lets the environment reach the app.
#
# --launchd LABEL traces a launchd-managed agent (Dock, Finder, ...), which cannot be exec'd by hand:
# as root it sets the tracer variables in the user's launchd domain (`launchctl asuser <uid>
# launchctl setenv`), runs `launchctl kickstart -k gui/<uid>/LABEL`, waits --settle seconds (default
# 15), unsets every variable it set (also on error) and prints the job's new pid. Every other agent
# that launchd starts during that window is traced too. Example: --launchd com.apple.Dock.agent.
#
# launch.sh --launchd-env on|off [--backtrace N] [--filter ..] [--skip ..] [--max-calls N] [--trace-dir D]
# is the same environment without the restart: `on` sets the tracer variables in the user's launchd
# domain and leaves them set (every app launchd or LaunchServices starts afterwards is traced, e.g. a
# Dock click or `open -a`; sandboxed apps fall back to their container, see README "Tracer"), `off`
# unsets every variable `on` can set. Run `off` when done.
#
# Output: the pid on stdout (last line); the app's stdout/stderr go to
# ~/sugarplum-probe/logs/<name>.log.
set -Eeuo pipefail

probe_home="${SUGARPLUM_HARNESS_PROBE_HOME:-$HOME/sugarplum-probe}"
trace=0
relaunch=0
direct=0
bt=${SUGARPLUM_HARNESS_TRACE_BACKTRACE:-0}
filter=${SUGARPLUM_HARNESS_TRACE_FILTER:-}
skip=${SUGARPLUM_HARNESS_TRACE_SKIP:-}
max_calls=${SUGARPLUM_HARNESS_TRACE_MAX_CALLS:-}
trace_dir=${SUGARPLUM_HARNESS_TRACE_DIR:-}
launchd=""
launchd_env=""
settle=15
extra_env=()
app=""
app_args=()

while [[ $# -gt 0 ]]; do
    case "$1" in
    --trace) trace=1 ;;
    --relaunch) relaunch=1 ;;
    --direct) direct=1 ;;
    --backtrace) bt=$2; shift ;;
    --filter) filter=$2; shift ;;
    --skip) skip=$2; shift ;;
    --max-calls) max_calls=$2; shift ;;
    --trace-dir) trace_dir=$2; shift ;;
    --launchd) launchd=$2; shift ;;
    --launchd-env) launchd_env=$2; shift ;;
    --settle) settle=$2; shift ;;
    --env) extra_env+=("$2"); shift ;;
    --) shift; app_args=("$@"); break ;;
    -*) echo "launch.sh: unknown option $1" >&2; exit 2 ;;
    *) if [[ -z "$app" ]]; then app=$1; else echo "launch.sh: extra argument $1" >&2; exit 2; fi ;;
    esac
    shift
done
as_root() {
    if [[ -n "${SUGARPLUM_HARNESS_SUDO_PASSWORD:-}" ]]; then
        printf '%s\n' "$SUGARPLUM_HARNESS_SUDO_PASSWORD" | sudo -S -p '' "$@"
    else
        sudo "$@"
    fi
}

launchd_vars=(DYLD_INSERT_LIBRARIES SUGARPLUM_HARNESS_TRACE_DIR SUGARPLUM_HARNESS_TRACE_BACKTRACE
    SUGARPLUM_HARNESS_TRACE_FILTER SUGARPLUM_HARNESS_TRACE_SKIP SUGARPLUM_HARNESS_TRACE_MAX_CALLS)
set_vars=()
cleanup_launchd() {
    local v
    for v in ${set_vars[@]+"${set_vars[@]}"}; do
        as_root launchctl asuser "$uid" launchctl unsetenv "$v" </dev/null || true
    done
    set_vars=()
}
set_env() {
    as_root launchctl asuser "$uid" launchctl setenv "$1" "$2" </dev/null
    set_vars+=("$1")
    echo "launch.sh: launchd setenv $1=$2" >&2
}
# set_launchd_env: the tracer variables in the user's launchd domain (also creates the trace dir).
set_launchd_env() {
    dylib="$probe_home/libsugarplum-trace.dylib"
    [[ -f "$dylib" ]] || { echo "launch.sh: $dylib missing (run deploy.sh)" >&2; exit 1; }
    trace_dir=${trace_dir:-/tmp/sugarplum-trace}
    mkdir -p "$trace_dir"
    chmod 0777 "$trace_dir" 2>/dev/null || true
    set_env DYLD_INSERT_LIBRARIES "$dylib"
    set_env SUGARPLUM_HARNESS_TRACE_DIR "$trace_dir"
    [[ "$bt" == 0 ]] || set_env SUGARPLUM_HARNESS_TRACE_BACKTRACE "$bt"
    [[ -z "$filter" ]] || set_env SUGARPLUM_HARNESS_TRACE_FILTER "$filter"
    [[ -z "$skip" ]] || set_env SUGARPLUM_HARNESS_TRACE_SKIP "$skip"
    [[ -z "$max_calls" ]] || set_env SUGARPLUM_HARNESS_TRACE_MAX_CALLS "$max_calls"
}

if [[ -n "$launchd_env" ]]; then
    [[ -z "$app" && -z "$launchd" ]] || { echo "launch.sh: --launchd-env takes no APP and not --launchd" >&2; exit 2; }
    uid=$(id -u)
    case "$launchd_env" in
    on)
        set_launchd_env
        echo "launch.sh: launchd environment set (trace dir $trace_dir); apps launched from now on are traced; run --launchd-env off when done" >&2
        ;;
    off)
        for v in "${launchd_vars[@]}"; do
            as_root launchctl asuser "$uid" launchctl unsetenv "$v" </dev/null || true
            echo "launch.sh: launchd unsetenv $v" >&2
        done
        ;;
    *) echo "launch.sh: --launchd-env takes on or off" >&2; exit 2 ;;
    esac
    exit 0
fi

if [[ -n "$launchd" ]]; then
    [[ -z "$app" ]] || { echo "launch.sh: --launchd takes no APP" >&2; exit 2; }
    uid=$(id -u)
    trap cleanup_launchd EXIT
    set_launchd_env
    as_root launchctl kickstart -k "gui/$uid/$launchd" </dev/null >&2
    echo "launch.sh: $launchd restarted with the tracer; trace dir $trace_dir; settling $settle s" >&2
    sleep "$settle"
    cleanup_launchd
    trap - EXIT
    pid=$(as_root launchctl print "gui/$uid/$launchd" </dev/null | awk '/^[[:space:]]*pid =/{print $3; exit}')
    [[ -n "$pid" ]] || { echo "launch.sh: $launchd has no pid after the restart" >&2; exit 1; }
    echo "$pid"
    exit 0
fi

[[ -n "$app" ]] || { echo "usage: launch.sh [options] APP [-- args]" >&2; exit 2; }

if [[ -d "$app" && "$app" == *.app ]]; then
    exe=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")
    binary="$app/Contents/MacOS/$exe"
elif [[ -x "$app" ]]; then
    binary=$app
else
    bundle=$(mdfind "kMDItemCFBundleIdentifier == '$app'" | head -n 1)
    [[ -n "$bundle" ]] || { echo "launch.sh: cannot resolve $app" >&2; exit 1; }
    exe=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$bundle/Contents/Info.plist")
    binary="$bundle/Contents/MacOS/$exe"
fi
[[ -x "$binary" ]] || { echo "launch.sh: $binary is not executable" >&2; exit 1; }
name=$(basename "$binary")

# A sandboxed app (Calculator, ...) may only write inside its container, so --trace points the
# tracer there unless a directory was given. The dir is created here (we own the container).
if [[ $trace -eq 1 && -z "$trace_dir" ]]; then
    trace_dir=/tmp/sugarplum-trace
    info="$(dirname "$(dirname "$binary")")/Info.plist"
    if [[ -f "$info" ]] && codesign -d --entitlements - "$binary" 2>&1 | grep -q 'com.apple.security.app-sandbox'; then
        bundle_id=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$info")
        trace_dir="$HOME/Library/Containers/$bundle_id/Data/sugarplum-trace"
        mkdir -p "$trace_dir"
        echo "launch.sh: $name is sandboxed; trace dir is $trace_dir" >&2
    fi
fi

uid=$(id -u)
user=$(id -un)
mkdir -p "$probe_home/logs"
log="$probe_home/logs/$name.log"
pidfile="$probe_home/logs/$name.pid"

if [[ $relaunch -eq 1 ]]; then
    pkill -x "$name" 2>/dev/null || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -x "$name" >/dev/null || break; sleep 0.3; done
    sleep 1   # let LaunchServices notice the exit before `open -n`
fi

env_args=()
if [[ $trace -eq 1 ]]; then
    dylib="$probe_home/libsugarplum-trace.dylib"
    [[ -f "$dylib" ]] || { echo "launch.sh: $dylib missing (run deploy.sh)" >&2; exit 1; }
    env_args+=("DYLD_INSERT_LIBRARIES=$dylib"
        "SUGARPLUM_HARNESS_TRACE_DIR=$trace_dir"
        "SUGARPLUM_HARNESS_TRACE_BACKTRACE=$bt")
    [[ -z "$filter" ]] || env_args+=("SUGARPLUM_HARNESS_TRACE_FILTER=$filter")
    [[ -z "$skip" ]] || env_args+=("SUGARPLUM_HARNESS_TRACE_SKIP=$skip")
    [[ -z "$max_calls" ]] || env_args+=("SUGARPLUM_HARNESS_TRACE_MAX_CALLS=$max_calls")
fi
[[ ${#extra_env[@]} -eq 0 ]] || env_args+=("${extra_env[@]}")

if [[ -d "$app" && "$app" == *.app && $trace -eq 0 && $direct -eq 0 && ${#extra_env[@]} -eq 0 && ${#app_args[@]} -eq 0 ]]; then
    # The first `open` after a fresh codesign can fail while LaunchServices re-registers the bundle.
    open_err=""
    for attempt in 1 2 3; do
        if open_err=$(as_root launchctl asuser "$uid" sudo -u "$user" /usr/bin/open -n "$app" 2>&1 </dev/null); then
            break
        fi
        sleep 2
        [[ $attempt -lt 3 ]] || { echo "launch.sh: open $app failed: $open_err" >&2; exit 1; }
    done
    for _ in $(seq 1 50); do
        pid=$(pgrep -n -x "$name" || true)
        [[ -n "$pid" ]] && break
        sleep 0.2
    done
    [[ -n "${pid:-}" ]] || { echo "launch.sh: open $app did not start $name" >&2; exit 1; }
    sleep 1
    kill -0 "$pid" 2>/dev/null || { echo "launch.sh: $name exited right after open" >&2; exit 1; }
    echo "$pid"
    exit 0
fi

rm -f "$pidfile"
# The inner shell records its pid, then execs the app, so the recorded pid is the app's. The
# outer command stays in the background (sudo waits for the app) and detaches from our stdio.
# shellcheck disable=SC2016  # $$ and $@ must expand in the inner shell
as_root launchctl asuser "$uid" sudo -u "$user" /usr/bin/env ${env_args[@]+"${env_args[@]}"} \
    /bin/sh -c 'echo $$ > "$1"; log=$2; shift 2; exec "$@" >>"$log" 2>&1 </dev/null' sh \
    "$pidfile" "$log" "$binary" ${app_args[@]+"${app_args[@]}"} >/dev/null 2>&1 </dev/null &

for _ in $(seq 1 50); do
    [[ -s "$pidfile" ]] && break
    sleep 0.2
done
[[ -s "$pidfile" ]] || { echo "launch.sh: $name did not start (see $log)" >&2; exit 1; }
pid=$(cat "$pidfile")
sleep 0.5
kill -0 "$pid" 2>/dev/null || { echo "launch.sh: $name exited immediately (see $log)" >&2; tail -n 5 "$log" >&2; exit 1; }
echo "$pid"
