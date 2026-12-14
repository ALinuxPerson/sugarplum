#!/usr/bin/env bash
# Mac-side driver: runs `vm-test.sh finder-folder` once per path typed into Finder's Go to Folder
# dialog (SUGARPLUM_HARNESS_GOTO_PATH) and classifies each run as assert (LinkBinding::resolveBinding
# `_linkedBinding != this`), timeout (status 124) or other.
# Copies each remote run dir to logs/vm/debian13-vm/ and appends a TSV summary there.
# Usage: harness/tools/finder-goto-bisect.sh PATH...
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
if (( $# == 0 )); then
    echo "Usage: $0 PATH..." >&2
    exit 2
fi
out=$root/logs/vm/debian13-vm
mkdir -p "$out"
tsv=$out/finder-goto-bisect-$(date +%Y%m%d-%H%M%S).tsv
printf 'path\tfinder_status\trunner_rc\tresult\tthermal\tdyld_mtime_same\tlogs\n' | tee "$tsv"
tmp=$(mktemp)
trap 'rm -f "$tmp"' EXIT
for p in "$@"; do
    set +e
    SUGARPLUM_HARNESS_GOTO_PATH=$p "$here/vm-test.sh" finder-folder 2>&1 | tee "$tmp"
    rc=${PIPESTATUS[0]}
    remote=$(sed -n 's/^LOGS=//p' "$tmp" | head -1 | tr -d '\r')
    status=$(sed -n 's/^Finder status=\([0-9]*\).*/\1/p' "$tmp" | tail -1)
    thermal=$(grep -o 'host_thermal=[a-z]*' "$tmp" | cut -d= -f2 | awk '!seen[$0]++' | paste -sd, -)
    result=no-logs
    same=unknown
    local_dir=-
    if [[ -n $remote ]]; then
        "$root/harness/vm/vm-scp.sh" -r "vm:$remote" "$out/" >&2
        local_dir=$out/$(basename "$remote")
        if [[ -d $local_dir ]]; then
            cp "$tmp" "$local_dir/vm-test.log"
            if grep -Fq '_linkedBinding != this' "$local_dir/app.log" 2>/dev/null; then
                result=assert
            elif [[ $status == 124 ]]; then
                result=timeout
            else
                result=other
            fi
            line=$(grep 'Stock dyld mtime before=' "$local_dir/harness.log" 2>/dev/null | tail -1)
            if [[ -n $line ]]; then
                before=${line#*before=}
                before=${before%% after=*}
                after=${line##*after=}
                if [[ $before == "$after" ]]; then same=yes; else same=no; fi
            fi
            local_dir=${local_dir#"$root"/}
        else
            result=no-logs
            local_dir=-
        fi
    fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$p" "${status:--}" "$rc" "$result" "${thermal:--}" "$same" "$local_dir" | tee -a "$tsv"
done
echo "Summary: $tsv"
