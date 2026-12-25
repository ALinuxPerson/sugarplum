#!/usr/bin/env bash
# Offline tests (no VM, no Darling) of `just vm-test icons`, with made-up log lines and a fake prefix:
#  1. sugarplum-vm-check-icons.sh passes a run on a warm icon store only if Dock found both icons in it, and one on a cold
#     store only if the agent stored the icon of each app after Dock missed it. Either way each service must start once,
#     announce itself and not crash;
#  2. sugarplum-vm-dock.sh writes the state of the store that the check reads;
#  3. sugarplum-vm-icons.sh turns debug-level os_log on for the services in the prefix of the icons mode, and in the others
#     only for SUGARPLUM_HARNESS_OS_LOG_DEBUG=1.
# Needs Bash 5.
# shellcheck disable=SC2016 # literal text of the runners
set -Eeuo pipefail
((BASH_VERSINFO[0] >= 5)) || { echo "FAIL: needs Bash 5 (this is $BASH_VERSION); run it from the dev shell" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
fail() { echo "FAIL: $*" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# --- 1. the check ---------------------------------------------------------------------------------------------------
run=$tmp/run
line() { # PROCESS MESSAGE
    echo "2026-01-01 00:00:00+00 [$1]: com.apple.iconservices/default Debug: $2" >> "$run/icons.log"
}
bundle() { echo "<ISBundleIcon: 0x$2> Bundle URL: file:///System/Applications/$1.app/ type: (null)"; }
dock_lookup() { # APP RESULT, with a line of another process in between
    line 'Dock (20)' "STORE_LOOKUP: $(bundle "$1" d0) - (128.00, 128.00)@2x"
    line 'iconservicesagent (30)' 'STORE_LOOKUP_RESULT: not-found'
    line 'Dock (20)' "STORE_LOOKUP_RESULT: $2"
}
generate() { # ICON: the agent draws it
    line 'iconservicesagent (30)' "STORE_LOOKUP: $1 - (128.00, 128.00)@2x"
    line 'iconservicesagent (30)' 'STORE_LOOKUP_RESULT: not-found'
    line 'iconservicesagent (30)' "ISA_GENERATEING_IMAGE for $1 : (128.00, 128.00)@2x"
    line 'iconservicesagent (30)' "Generated image for icon $1 -- Validation token"
}
store() { # UUID: the agent stores what it drew last
    line 'iconservicesagent (30)' "ADDING_NEW_STORE_ENTRY with UUID: $1"
    line 'iconservicesd (10)' 'some other message'
    line 'iconservicesagent (30)' "Returning data with UUID: $1"
    line 'iconservicesagent (30)' "ADDED_INDEX_ITEM: INDEX-$1"
}
no_data() { line 'iconservicesagent (30)' 'Failed to generate data with error: Error Domain=NSOSStatusErrorDomain Code=-2582'; }
custom='<ISCustomIcon: 0xc0>'
tag='<ISTagIcon: 0xc1> Tag: app, Class: public.filename-extension'
new_run() { # [STATE]: a run directory with two healthy services; no state file without STATE
    rm -rf "$run"
    mkdir "$run"
    if [[ -n ${1:-} ]]; then echo "$1" > "$run/icon-store.txt"; fi
    echo 'Starting /System/Library/CoreServices/iconservicesd pid=10' > "$run/iconservicesd.stderr"
    echo 'Starting /System/Library/CoreServices/iconservicesagent pid=30' > "$run/iconservicesagent.stderr"
    line 'iconservicesd (10)' 'Stating IconServices store service with name: com.apple.iconservices.store. '
    line 'iconservicesagent (30)' 'Stating IconServices agent service with name: com.apple.iconservices'
}
warm_run() { new_run "${1-warm}"; dock_lookup TextEdit found; dock_lookup Calculator found; }
cold_run() {
    new_run cold
    dock_lookup TextEdit not-found
    generate "$(bundle TextEdit a1)"; store UUID-T
    generate "$custom"; no_data
    dock_lookup Calculator not-found
    generate "$(bundle Calculator a2)"; store UUID-C
}
accepts() { # NAME LINE...: the check passes and prints these lines
    local name=$1 out each
    shift
    out=$(bash "$here/sugarplum-vm-check-icons.sh" "$run" 2>&1) || fail "$name was refused: $out"
    for each; do grep -qxF "$each" <<< "$out" || fail "$name did not print '$each': $out"; done
}
refuses() { # NAME LINE: the check fails, and for this reason
    local out
    if out=$(bash "$here/sugarplum-vm-check-icons.sh" "$run" 2>&1); then fail "$1 passed: $out"; fi
    grep -qxF "$2" <<< "$out" || fail "$1 did not print '$2': $out"
}
drop() { # PATTERN: remove these lines from the log
    grep -v "$1" "$run/icons.log" > "$tmp/icons.log"
    mv "$tmp/icons.log" "$run/icons.log"
}

warm_run
accepts 'a warm run' 'ICONS store=warm' 'ICONS Dock cache hits Calculator=1 TextEdit=1' 'ICONS Dock cache misses Calculator=0 TextEdit=0'
warm_run ''
accepts 'a run without a state file' 'ICONS store=warm' 'ICONS Dock cache hits Calculator=1 TextEdit=1'
new_run warm; dock_lookup TextEdit found; dock_lookup Calculator not-found
refuses 'a warm miss' 'ICONS Dock cache hits Calculator=0 TextEdit=1'
# On a warm store, storing the icon again does not make up for the miss.
cold_run; echo warm > "$run/icon-store.txt"
refuses 'a cold sequence on a warm store' 'ICONS Dock cache hits Calculator=0 TextEdit=0'
warm_run lukewarm
refuses 'an unknown state' "Unknown icon store state 'lukewarm'"

cold_run
accepts 'a cold run' 'ICONS store=cold' 'ICONS Dock cache hits Calculator=0 TextEdit=0' \
    'ICONS Dock cache misses Calculator=1 TextEdit=1' 'ICONS agent generated Calculator=1 TextEdit=1' \
    'ICONS agent stored Calculator=1 TextEdit=1'
half_cold() { # [RESULT]: TextEdit's icon is stored, and Dock has looked Calculator up
    new_run cold
    dock_lookup TextEdit not-found
    generate "$(bundle TextEdit a1)"; store UUID-T
    dock_lookup Calculator "${1:-not-found}"
}
half_cold
refuses 'a cold run without an icon for Calculator' 'ICONS agent generated Calculator=0 TextEdit=1'
half_cold; generate "$(bundle Calculator a2)"; no_data
refuses 'a cold run in which the agent failed' 'ICONS agent stored Calculator=0 TextEdit=1'
half_cold; generate "$(bundle Calculator a2)"; no_data; generate "$custom"; store UUID-X; generate "$tag"; store UUID-Y
refuses 'a cold run that stored only other icons' 'ICONS agent stored Calculator=0 TextEdit=1'
half_cold; generate "$(bundle Calculator a2)"; store UUID-C; drop 'ADDED_INDEX_ITEM: INDEX-UUID-C'
refuses 'a cold run without the index item' 'ICONS agent stored Calculator=0 TextEdit=1'
half_cold found; generate "$(bundle Calculator a2)"; store UUID-C
refuses 'a cold run in which Dock did not miss' 'ICONS agent stored Calculator=0 TextEdit=1'

for state in warm cold; do
    for job in iconservicesd iconservicesagent; do
        "${state}_run"; drop "\[$job .*Stating"
        refuses "a $state run in which $job is silent" "ICONS job=$job starts=1 service_announcements=0"
        "${state}_run"; echo "Starting /System/Library/CoreServices/$job pid=99" >> "$run/$job.stderr"
        refuses "a $state run with two starts of $job" "ICONS job=$job starts=2 service_announcements=1"
        "${state}_run"; echo '[crash_trace] signal=11 code=1' >> "$run/$job.stderr"
        refuses "a $state run in which $job crashed" "ICONS job=$job starts=1 service_announcements=1"
    done
done

# --- 2. the state of the store ----------------------------------------------------------------------------------------
dock=$here/sugarplum-vm-dock.sh
block=$(sed -n '/^if .*database_mode:-} == icons ]]; then$/,/^fi$/p' "$dock")
[[ $block == *icon-store.txt* ]] || fail 'the Dock runner does not write icon-store.txt'
state_of() { # DATABASE_MODE PREFIX
    rm -f "$tmp/icon-store.txt"
    # shellcheck disable=SC2034 # read by the eval'd block
    (database_mode=$1 DPREFIX=$2 logs=$tmp; eval "$block")
    cat "$tmp/icon-store.txt" 2>/dev/null || echo none
}
index=$tmp/store-prefix/var/db/aqua-icon-cache/com.apple.iconservices/store.index
[[ $(state_of icons "$tmp/store-prefix") == cold ]] || fail 'a prefix without an index is not cold'
mkdir -p "${index%/*}"
: > "$index"
[[ $(state_of icons "$tmp/store-prefix") == cold ]] || fail 'an empty index is not cold'
echo x > "$index"
[[ $(state_of icons "$tmp/store-prefix") == warm ]] || fail 'an index is not warm'
[[ $(state_of db "$tmp/store-prefix") == none ]] || fail 'the db mode writes a store state'
# Before Darling boots, and so before Dock and the services.
order=$(grep -oE '\$logs/icon-store.txt|^timeout -k 3 25 darling shell uname' "$dock" | sed 's/.* //; s/.*\///' | xargs)
[[ $order == 'icon-store.txt uname' ]] || fail "the store state is not recorded once, before Darling boots: $order"

# --- 3. the wrappers of the services ----------------------------------------------------------------------------------
stage=$tmp/home/sugarplum-work/stage
mkdir -p "$stage/apple-lsd"
cp "$here/sugarplum-vm-os-log.sh" "$stage/"
for file in libapple-icons-shim.dylib libapple-icons-cache.dylib system.sb com.apple.iconservicesagent.sb \
    com.apple.iconservicesd.sb iconservicesagent iconservicesd; do
    : > "$stage/apple-lsd/$file"
done
python3 -I - "$stage/apple-lsd" <<'PY'
import plistlib, sys
from pathlib import Path
for name, more in (("iconservicesd", {"UserName": "_iconservices"}), ("iconservicesagent", {})):
    label = "com.apple.iconservices." + name
    job = {"Label": label, "ProgramArguments": ["/System/Library/CoreServices/" + name], **more}
    Path(sys.argv[1], label + ".plist").write_bytes(plistlib.dumps(job))
PY
# As sugarplum-vm-apple-lsd.sh writes it with the switch on: its line must not reach the wrappers.
printf '%s\n' 'export DYLD_SHARED_REGION=private' 'export DYLD_INSERT_LIBRARIES=/x.dylib' \
    'export OS_ACTIVITY_MODE=debug' 'exec daemon' > "$tmp/first-wrapper.sh"
for name in icons dock-launch desktop; do
    for switch in 0 1; do
        prefix=$tmp/home/sugarplum-work/prefix-apple-$name
        rm -rf "$prefix"
        mkdir -p "$prefix/usr/local/libexec" "$prefix/System/Library/"{CoreServices,LaunchDaemons} "$prefix/var/log"
        HOME=$tmp/home DPREFIX=$prefix SUGARPLUM_HARNESS_OS_LOG_DEBUG=$switch \
            bash "$here/sugarplum-vm-icons.sh" "$tmp/first-wrapper.sh" || fail "sugarplum-vm-icons.sh failed for $name"
        want=$switch
        if [[ $name == icons ]]; then want=1; fi
        for job in iconservicesd iconservicesagent; do
            wrapper=$prefix/usr/local/libexec/$job.sh
            got=$(grep -cx 'export OS_ACTIVITY_MODE=debug' "$wrapper" || true)
            [[ $got == "$want" ]] || fail "$job in prefix-apple-$name with the switch at $switch: $got debug lines, not $want"
            [[ $(head -1 "$wrapper") == 'export DYLD_SHARED_REGION=private' && $(tail -1 "$wrapper") == 'exec "$@"' ]] ||
                fail "$job's wrapper in prefix-apple-$name is not complete"
            if grep -qE '/x\.dylib|exec daemon' "$wrapper"; then fail "$job's wrapper has lines of the first wrapper that it must drop"; fi
        done
    done
done
echo 'icons: ok'
