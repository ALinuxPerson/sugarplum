#!/usr/bin/env bash
# VM side: garbage collection for ~/sugarplum-work and our files in /tmp. Lists what it would delete;
# --apply deletes it and refuses while a VM run, compositor or darlingserver is live.
#   bash ~/sugarplum-work/stage/sugarplum-vm-gc.sh [--apply]
# Removed: run logs beyond the newest SUGARPLUM_HARNESS_GC_KEEP_RUNS (5) of each kind and older than
# SUGARPLUM_HARNESS_GC_AGE_HOURS (24), prefix copies left inside run logs, Darwin system logs inside prefixes,
# and, once nothing in them changed for that many hours, unlisted prefixes, mktemp copies (NAME.XXXXXX),
# transfer archives and superseded binaries in stage/. A `.keep` file in a directory protects it.
# Never touched: media/, secrets/, bin/, backup*/, the prefixes in $keep_prefixes and their system files.
set -u
shopt -s nullglob
apply=0
case ${1:-} in
    '') ;;
    --apply) apply=1 ;;
    *) echo "Usage: $0 [--apply]" >&2; exit 2 ;;
esac
work=${SUGARPLUM_HARNESS_WORK:-$HOME/sugarplum-work}
tmp=${SUGARPLUM_HARNESS_GC_TMP:-/tmp}
keep_runs=${SUGARPLUM_HARNESS_GC_KEEP_RUNS:-5}
age_hours=${SUGARPLUM_HARNESS_GC_AGE_HOURS:-24}
[[ $keep_runs =~ ^[0-9]+$ && $age_hours =~ ^[0-9]+$ ]] || { echo 'KEEP_RUNS and AGE_HOURS must be whole numbers' >&2; exit 2; }
# Prefixes the runners reuse. Add a runner's new prefix here.
keep_prefixes=' calculator-vm finder-diag apple-session apple-lsd-finder apple-db apple-icons apple-dock-launch apple-desktop memory-entry mach-relay apple-skylight mixed-skylight '
[[ -d $work/logs ]] || { echo "No run logs in $work" >&2; exit 1; }

processes=$(ps -A -o args=)
busy=$(grep -E 'sugarplum-vm-[a-z-]+\.(sh|py)|(^|/)darlingserver |/sugarplum-windowserver |/sugarplum-session' <<<"$processes" |
    grep -v 'sugarplum-vm-gc')
if [[ -n $busy ]]; then
    echo "VM in use:"
    cut -c1-160 <<<"$busy"
    if ((apply)); then
        echo 'Nothing deleted. Run again after it finishes.' >&2
        exit 3
    fi
fi

total_kb=0
failed=0
# drop LABEL PATH...: report and, with --apply, delete. Symlinked entries are removed, never followed.
drop() {
    local label=$1 path kb sum=0 count=0 big=
    shift
    for path; do
        [[ -e $path || -L $path ]] || continue
        kb=$(du -sk "$path" 2>/dev/null | awk '{print $1; exit}')
        kb=${kb:-0}
        sum=$((sum + kb))
        count=$((count + 1))
        if ((kb >= 10240)); then big+="    $((kb / 1024)) MB  ${path#"$work"/}"$'\n'; fi
        if ((apply)) && ! rm -rf -- "$path" 2>/dev/null; then
            # Overlay work directories hold entries only root can remove.
            SUDO_ASKPASS=$work/stage/vm-askpass.sh sudo -A rm -rf -- "$path" || failed=1
        fi
    done
    ((count)) || return 0
    total_kb=$((total_kb + sum))
    printf '%s: %d item(s), %d MB\n%s' "$label" "$count" $((sum / 1024)) "$big"
}

# True when no file below $1 changed within the age limit and there is no .keep marker. Directory times
# do not count: deleting system logs below updates them.
stale() {
    [[ ! -e $1/.keep ]] || return 1
    ((age_hours)) || return 0
    [[ -z $(find "$1" -type f -mmin -$((age_hours * 60)) -print 2>/dev/null | head -n 1) ]]
}

# Old run logs. A kind is the name without its timestamp and random suffix.
current=
if [[ -L $work/session/current ]]; then current=$(basename "$(readlink "$work/session/current")"); fi
old=()
# Run names have no spaces, and newest-first order needs ls.
# shellcheck disable=SC2012
while IFS= read -r name; do
    [[ -n $name && $name != "$current" ]] || continue
    if stale "$work/logs/$name"; then old+=("$work/logs/$name"); fi
done < <(ls -1t "$work/logs" | awk -v keep="$keep_runs" '{
    kind = $0
    sub(/-?[0-9]{8}-[0-9]{6}.*/, "", kind)
    sub(/[0-9]*\.[A-Za-z0-9]{6,8}$/, "", kind)
    if (++seen[kind] > keep) print
}')
drop 'Old run logs' ${old[@]+"${old[@]}"}
drop 'Prefix copies inside run logs' "$work"/logs/*/incomplete-prefix "$work"/logs/*/uninitialized

# Unlisted prefixes and interrupted or one-off mktemp copies.
copies=()
for dir in "$work"/prefix-* "$work"/*.??????; do
    [[ -d $dir && ! -L $dir && $dir != *.workdir ]] || continue
    name=${dir##*/}
    [[ $keep_prefixes != *" ${name#prefix-} "* ]] || continue
    if stale "$dir"; then
        copies+=("$dir")
        echo "  unused: $name"
    fi
done
drop 'Unused prefixes and scratch copies' ${copies[@]+"${copies[@]}"}

# Overlay work directories whose prefix is gone, including those removed just now.
orphans=()
for dir in "$work"/*.workdir; do
    prefix=${dir%.workdir}
    if [[ ! -d $prefix || " ${copies[*]-} " == *" $prefix "* ]]; then orphans+=("$dir"); fi
done
drop 'Orphaned work directories' ${orphans[@]+"${orphans[@]}"}

# Darwin's system logs grow without bound inside every prefix. Runners copy what they need to logs/.
system_logs=()
for dir in "$work"/prefix-* "$work"/*.??????/prefix; do
    [[ -d $dir && ! -L $dir && " ${copies[*]-} " != *" $dir "* ]] || continue
    [[ ! -L $dir/var && ! -L $dir/var/log ]] || continue
    system_logs+=("$dir"/var/log/libtrace_messages.* "$dir"/var/log/system.log* "$dir"/var/log/asl/*.asl)
done
drop 'Prefix system logs' ${system_logs[@]+"${system_logs[@]}"}

# Transfer archives already unpacked or installed, numbered one-off binaries and macOS metadata files.
staged=()
for file in "$work"/stage/*.tar.zst "$work"/stage/*.tgz "$work"/stage/*.pre[0-9]* "$work"/stage/*.cp[0-9]* \
    "$work"/stage/*-cp[0-9]*; do
    if stale "$file"; then staged+=("$file"); fi
done
drop 'Stale staged files' ${staged[@]+"${staged[@]}"} "$work"/stage/._*

# Window backing files, pixel dumps, SkyLight logs and run directories in /tmp have no owner once nothing is running.
if [[ -z $busy ]]; then
    leftovers=()
    for file in "$tmp"/sugarplum/{surfaces,dumps,logs}/* "$tmp"/aqua-paired-vm.* "$tmp"/aqua-vt-watchdog.* "$tmp"/sugarplum-cursor-*; do
        if [[ -O $file ]]; then leftovers+=("$file"); fi
    done
    drop 'Leftovers in /tmp' ${leftovers[@]+"${leftovers[@]}"}
fi

if ((apply)); then
    echo "Deleted $((total_kb / 1024)) MB"
else
    echo "Would delete $((total_kb / 1024)) MB. Run with --apply to delete."
fi
df -h "$work" | tail -n 1
exit "$failed"
