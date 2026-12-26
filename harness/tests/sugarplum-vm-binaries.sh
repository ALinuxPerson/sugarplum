#!/usr/bin/env bash
# Sourced by the VM runners that start a compositor or a probe: proves which binaries of ours a run used.
# aqua_check_binaries COMPOSITOR_PID PREFIX   call it once the compositor is up and everything is installed in the prefix,
#                                             before the first app. Either argument may be empty.
# `just vm-test` stages ~/sugarplum-work/stage/manifest.sha256, the hashes of the files built from the working tree, and passes
# its hash in SUGARPLUM_HARNESS_MANIFEST. The function checks that
#   - the manifest is that one, and every file it lists is as it says;
#   - the running compositor (/proc/PID/exe, not the file on disk) is the listed one;
#   - every file of ours in the prefix is a listed one: a copy an earlier run left there fails.
# It prints a `BINARY OK|STALE sha256 path` line for the compositor and each file in the prefix, any `NOT THE CURRENT TREE`
# line of the manifest, and `BINARIES CURRENT`, `BINARIES NOT THE CURRENT TREE`, `BINARIES STALE` (returns 1), or
# `BINARIES UNKNOWN` when the runner was not started by `just vm-test`. All of it is in $logs/binaries.txt, with the manifest
# in $logs/manifest.sha256.
# The caller supplies $work, $stage and $logs.
# shellcheck disable=SC2154

# Tests override it.
aqua_binaries_proc=${aqua_binaries_proc:-/proc}

aqua_check_binaries() {
    local out rc=0
    out=$(aqua_binaries_report "$@") || rc=$?
    printf '%s\n' "$out" | tee "$logs/binaries.txt"
    return "$rc"
}

aqua_binaries_report() {
    local pid=$1 prefix=$2 manifest=$stage/manifest.sha256 want=${SUGARPLUM_HARNESS_MANIFEST:-} stale=0 hash path name staged find_names=()
    local compositor=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}
    if [[ -s $manifest ]]; then
        cp "$manifest" "$logs/manifest.sha256"
    elif [[ -n $want ]]; then
        echo "BINARIES STALE $manifest is missing"
        return 1
    else
        echo 'BINARIES UNKNOWN nothing was staged by just vm-stage'
        return 0
    fi
    if [[ -n $want && $(sha256sum < "$manifest" | cut -d' ' -f1) != "$want" ]]; then
        echo 'STALE the manifest is not the one just vm-test staged: another vm-stage or vm-test ran since'
        stale=1
    fi
    # Prints `path: FAILED` for each file that differs.
    (cd ~ && LC_ALL=C sha256sum --quiet -c "$manifest" 2>&1) || stale=1

    if [[ -n $pid ]]; then
        hash=$(sha256sum < "$aqua_binaries_proc/$pid/exe" | cut -d' ' -f1) || hash=unreadable
        if grep -qxF "$hash  ${compositor#"$HOME"/}" "$manifest"; then
            echo "BINARY OK $hash $compositor (running, pid $pid)"
        else
            echo "BINARY STALE $hash $compositor (running, pid $pid)"
            stale=1
        fi
    fi

    if [[ -n $prefix ]]; then
        staged=$(aqua_binaries_staged "$manifest")
        while read -r _ name; do find_names+=(-o -name "$name"); done <<< "$staged"
        while IFS= read -r path; do
            hash=$(sha256sum < "$path" | cut -d' ' -f1)
            if grep -qxF "$hash ${path##*/}" <<< "$staged"; then
                echo "BINARY OK $hash $path"
            else
                echo "BINARY STALE $hash $path"
                stale=1
            fi
        done < <(find "$prefix" -xdev -type f \( "${find_names[@]:1}" \) 2>/dev/null | sort)
    fi

    grep '^# NOT THE CURRENT TREE' "$manifest" | cut -c3- || true
    if ((stale)); then
        echo 'BINARIES STALE this run does not use the binaries just vm-test staged'
        return 1
    elif [[ -z $want ]]; then
        echo 'BINARIES UNKNOWN not started by just vm-test: they match the last just vm-stage, not necessarily the working tree'
    elif grep -q '^# NOT THE CURRENT TREE' "$manifest"; then
        echo "BINARIES NOT THE CURRENT TREE manifest $want"
    else
        echo "BINARIES CURRENT manifest $want"
    fi
}

# `sha256 name` for each binary of ours in the manifest, with the name it has in a prefix. The tracer is left out: a run that
# uses it installs it later, when it launches an app.
aqua_binaries_staged() {
    sed -n 's|^\([0-9a-f]\{64\}\)  sugarplum-work/stage/\(.*/\)\{0,1\}\([^/]*\)$|\1 \3|p' "$1" |
        sed 's/ dyld-cache-probe$/ dyld/; s/ iokitd-patched$/ iokitd/' |
        grep -vE '\.(sh|py|gdb|txt|plist|sb|conf|desktop)$| libsugarplum-trace\.dylib$| sugarplum-windowserver$'
}
