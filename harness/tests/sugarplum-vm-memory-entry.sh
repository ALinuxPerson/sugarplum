#!/usr/bin/env bash
# Runs stage/memory-entry-probe (harness/probes/memory_entry_probe.c) under Darling in its own isolated prefix and checks
# from Linux that a file-backed Mach memory entry really shares pages with the host file:
#  - the probe runs with --file /Volumes/SystemRoot/tmp/sugarplum/<unique>.bin --hold-ms 5000;
#  - while the child holds, this script writes pattern C into the host file /tmp/sugarplum/<unique>.bin
#    (the child must see it through its Mach mapping);
#  - after the probe exits, cmp checks that the host file holds patterns A and B at the offsets the probe printed.
# Prints the probe's CASE lines, HOST file-has-A/B PASS|FAIL lines and a SUMMARY; exit 0 only if everything passed and
# the stock /usr/local/libexec/darling/usr/lib/dyld mtime did not change. Runs on the VM from ~/sugarplum-work/stage
# (`just vm-test memory-entry`). Logs: ~/sugarplum-work/logs/memory-entry-<timestamp>/.
# Environment kept minimal: no AppKit, shared cache or dyld overrides (no DYLD_*, DARLING_DYLD_CACHE_PROBE_IMAGE, crash
# tracer insertion); the probe is plain C against Darling's libSystem. Optional: PROBE_TRANSPORT=special|registered|bootstrap.
# `set -Eeuo pipefail`: the steps that may fail without failing the run (the probe's exit status, a pattern line the probe did
# not print, a host file that is not there) are handled where they happen; anything else, including Darling not booting,
# ends the run with a SUMMARY FAIL. harness.log in the run directory has the whole output and `THERMAL ... host_thermal=` lines
# at the start and the end (the Mac's thermal state, see sugarplum-vm-thermal.sh).
set -Eeuo pipefail
work=$HOME/sugarplum-work; stage=$work/stage; probe=$stage/memory-entry-probe
export DPREFIX=$work/prefix-memory-entry
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
# shellcheck source=harness/tests/sugarplum-vm-thermal.sh
source "$stage/sugarplum-vm-thermal.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"
run=$work/logs/memory-entry-$(date +%Y%m%d-%H%M%S); mkdir -p "$run"
exec > >(tee "$run/harness.log") 2>&1
thermal_note start
fail() { echo "SUMMARY FAIL $* logs=$run"; exit 1; }
aqua_prefix_ensure base "$DPREFIX" || fail "the prefix could not be assembled"
log=$run/probe.log
unique=memory-entry-$$-$(date +%s)
host_file=/tmp/sugarplum/$unique.bin
guest_file=/Volumes/SystemRoot$host_file
stock=/usr/local/libexec/darling/usr/lib/dyld; prior=$(stat -c '%y' "$stock")
hold_ms=5000
probe_pid=
cleanup() {
  if [[ -n $probe_pid ]]; then kill "$probe_pid" 2>/dev/null || true; fi
  timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
  if [[ -f $host_file ]]; then mv -f "$host_file" "$run/host-file.bin"; fi
}
trap cleanup EXIT
logs=$run aqua_check_binaries '' "$DPREFIX" || fail "stale binaries (binaries.txt)"
[[ -x $probe ]] || fail "missing $probe (run it through just vm-test)"
mkdir -p /tmp/sugarplum
chmod 1777 /tmp/sugarplum 2>/dev/null || true  # another user's directory cannot be changed, and need not be
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
# A Darling that does not boot is a failure of the run, not a probe result.
if ! timeout -k 3 30 darling shell uname -a </dev/null >> "$run/darling-boot.log" 2>&1; then
  tail -n 10 "$run/darling-boot.log" || true
  fail "darling did not boot (darling-boot.log)"
fi

timeout -k 3 90 darling shell "/Volumes/SystemRoot$probe" --file "$guest_file" --hold-ms "$hold_ms" \
  --transport "${PROBE_TRANSPORT:-special}" </dev/null > "$log" 2>&1 &
probe_pid=$!

# Wait until the child is holding, then write pattern C into the host file from this (Linux) side.
holding=0
for _ in $(seq 600); do
  if grep -q '^INFO file-late-write holding' "$log" 2>/dev/null; then holding=1; break; fi
  kill -0 "$probe_pid" 2>/dev/null || break
  sleep 0.1
done
pattern_of() { # LETTER FIELD(offset|text) from the last INFO file line; empty if the probe printed none
  { tail -n 200 "$log" | grep '^INFO file path=' | tail -1 | sed -n "s/.* $1@\([0-9]*\)=\([A-Za-z0-9-]*\).*/\\$2/p"; } || true
}
c_off=$(pattern_of C 1); c_txt=$(pattern_of C 2)
if [[ $holding == 1 && -n $c_off && -f $host_file ]]; then
  printf '%s' "$c_txt" | dd of="$host_file" bs=1 seek="$c_off" conv=notrunc 2>/dev/null
  echo "HOST wrote C ($c_txt) at +$c_off" | tee -a "$run/host-checks.log"
else
  echo "HOST did not write C (holding=$holding offset=$c_off file=$([[ -f $host_file ]] && echo present || echo absent))" | tee -a "$run/host-checks.log"
fi
probe_rc=0
wait "$probe_pid" || probe_rc=$?
probe_pid=
cat "$log"

for letter in A B; do
  off=$(pattern_of "$letter" 1); txt=$(pattern_of "$letter" 2)
  if [[ -n $off && -f $host_file ]] && dd if="$host_file" bs=1 skip="$off" count="${#txt}" 2>/dev/null | cmp -s - <(printf '%s' "$txt"); then
    echo "HOST file-has-$letter PASS +$off $txt"
  else
    echo "HOST file-has-$letter FAIL +${off:-?} ${txt:-?}"
  fi
done | tee -a "$run/host-checks.log"
host_fail=$(grep -c '^HOST file-has-.* FAIL' "$run/host-checks.log" || true)

after=$(stat -c '%y' "$stock")
dyld=unchanged; [[ $prior == "$after" ]] || dyld=CHANGED
echo "dyld mtime before=$prior after=$after" | tee -a "$run/host-checks.log"
case_fail=$(grep -c '^CASE .* FAIL' "$log" || true)
result=$(grep '^RESULT' "$log" || echo 'RESULT missing')
ok=PASS
if [[ $probe_rc != 0 || $case_fail != 0 || $host_fail != 0 || $dyld != unchanged || $result == *missing* || $holding != 1 ]]; then ok=FAIL; fi
thermal_note end
echo "SUMMARY $ok probe-rc=$probe_rc $result case-fail=$case_fail host-fail=$host_fail dyld=$dyld host_thermal=$thermal_state logs=$run"
[[ $ok == PASS ]]
