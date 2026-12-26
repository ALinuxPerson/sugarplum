#!/usr/bin/env bash
# Offline test of sugarplum-vm-gc.sh against a fake work directory and a stub ps. Runs on macOS and Linux.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
work=$tmp/work
mkdir -p "$tmp/bin" "$tmp/tmp" "$work"/{logs,stage,session,media,bin,backup-x,secrets}
printf '#!/bin/sh\ncat "%s/ps"\n' "$tmp" >"$tmp/bin/ps"
chmod +x "$tmp/bin/ps"
: >"$tmp/ps"
export PATH=$tmp/bin:$PATH SUGARPLUM_HARNESS_WORK=$work SUGARPLUM_HARNESS_GC_TMP=$tmp/tmp SUGARPLUM_HARNESS_GC_KEEP_RUNS=1

fail() { echo "FAIL: $*" >&2; exit 1; }
gone() { for f; do [[ ! -e $work/$f ]] || fail "kept $f"; done; }
kept() { for f; do [[ -e $work/$f ]] || fail "deleted $f"; done; }
file() { mkdir -p "$(dirname "$work/$1")"; echo x >"$work/$1"; }
age() { find "$work" -exec touch -t 202001010000 {} +; }

file logs/dock-20200101-000000.aaaaaa/harness.log
file logs/dock-20200102-000000.bbbbbb/harness.log
file logs/finder-20200101-000000.cccccc/harness.log
file logs/native-events-20200101-000000.dddddd/incomplete-prefix/System/x
file prefix-apple-desktop/var/log/libtrace_messages.log
file prefix-apple-desktop/var/log/asl/a.asl
file prefix-apple-desktop/var/log/apple-db.stderr
file prefix-apple-desktop/System/x
file prefix-apple-lsd/System/x
file prefix-apple-lsd.workdir/x
file prefix-mine/.keep
file prefix-mixed-skylight/System/x
file prefix-apple-skylight/System/x
file check.AbC123/prefix/x
file stage/darling.tar.zst
file stage/SkyLight.pre69
file stage/iokitd-patched
file stage/finder-images.txt
file media/dyld/cache
age
touch "$work/check.AbC123" "$work/check.AbC123/prefix"
touch -t 202001020000 "$work/logs/dock-20200102-000000.bbbbbb"
touch -t 202001010000 "$work/logs/dock-20200101-000000.aaaaaa"
file logs/session-20200101-000000.eeeeee/session.log
file logs/session-20990101-000000.ffffff/session.log
mkdir -p "$tmp/tmp/sugarplum/surfaces"
echo x >"$tmp/tmp/sugarplum/surfaces/1-1.shm"

bash "$here/sugarplum-vm-gc.sh" >/dev/null
kept logs/dock-20200101-000000.aaaaaa prefix-apple-lsd stage/darling.tar.zst

echo 'darlingserver /x 1000' >"$tmp/ps"
rc=0; bash "$here/sugarplum-vm-gc.sh" --apply >/dev/null 2>&1 || rc=$?
[[ $rc == 3 ]] || fail "busy VM exit status $rc"
kept prefix-apple-lsd prefix-apple-desktop/var/log/libtrace_messages.log

echo 'bash -c bash sugarplum-vm-gc.sh --apply' >"$tmp/ps"
bash "$here/sugarplum-vm-gc.sh" --apply >/dev/null
gone logs/dock-20200101-000000.aaaaaa logs/native-events-20200101-000000.dddddd/incomplete-prefix \
    prefix-apple-desktop/var/log/libtrace_messages.log prefix-apple-desktop/var/log/asl/a.asl \
    prefix-apple-lsd prefix-apple-lsd.workdir prefix-mixed-skylight check.AbC123 stage/darling.tar.zst stage/SkyLight.pre69
kept logs/dock-20200102-000000.bbbbbb logs/finder-20200101-000000.cccccc logs/native-events-20200101-000000.dddddd \
    logs/session-20200101-000000.eeeeee logs/session-20990101-000000.ffffff prefix-apple-desktop/System/x \
    prefix-apple-desktop/var/log/apple-db.stderr prefix-mine prefix-apple-skylight/System/x stage/iokitd-patched stage/finder-images.txt media/dyld/cache
[[ ! -e $tmp/tmp/sugarplum/surfaces/1-1.shm ]] || fail 'kept /tmp window file'
echo 'sugarplum-vm-gc: OK'
