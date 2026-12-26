#!/usr/bin/env bash
# Sourced by the VM runners that launch Apple apps under Darling (sugarplum-vm-apps.sh, the Finder and Dock runners).
# trace_setup <dir> prepares SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1: it installs the staged Big Sur tracer
# (libsugarplum-trace.dylib, built and staged by just vm-test when the variable is set) into $DPREFIX/usr/lib, creates <dir> and sets
#   trace_inserts  suffix for DYLD_INSERT_LIBRARIES (":/usr/lib/libsugarplum-trace.dylib")
#   trace_env      env arguments for the launch (SUGARPLUM_HARNESS_TRACE_DIR and the TRACE_* passthroughs)
# Both are empty without the variable, so the launch command line is unchanged. The caller supplies stage and DPREFIX.
# shellcheck disable=SC2154,SC2034
trace_setup() {
    local dir=$1 var
    trace_inserts=
    trace_env=()
    [[ ${SUGARPLUM_HARNESS_SKYLIGHT_TRACE:-} == 1 ]] || return 0
    [[ -f $stage/libsugarplum-trace.dylib ]] || {
        echo "SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1 but $stage/libsugarplum-trace.dylib is missing: set the variable on the Mac for just vm-test, which builds and stages it" >&2
        return 1
    }
    install -m 0755 "$stage/libsugarplum-trace.dylib" "$DPREFIX/usr/lib/libsugarplum-trace.dylib"
    trace_inserts=:/usr/lib/libsugarplum-trace.dylib
    mkdir -p "$dir"
    trace_env=("SUGARPLUM_HARNESS_TRACE_DIR=/Volumes/SystemRoot$dir")
    for var in BACKTRACE FILTER SKIP MAX_CALLS; do
        var=SUGARPLUM_HARNESS_TRACE_$var
        [[ -z ${!var:-} ]] || trace_env+=("$var=${!var}")
    done
}
