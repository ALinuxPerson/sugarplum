#!/usr/bin/env bash
# Configure Apple's process manager for native events, SDDM, Finder and Dock.
# build-apple-lsd.sh stages the daemon, RunningBoard, SkyLight and the shim.
# The session case prepares its prefix without starting a second compositor.
# shellcheck disable=SC2154 # os_log_env comes from sugarplum-vm-os-log.sh
set -Eeuo pipefail
umask 022
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
# Each mode assembles its own prefix from scratch with the layer it needs (sugarplum-vm-prefix.sh).
prefix=$work/prefix-apple-session
layer=base
case ${1:-native-events} in
    native-events)
        runner=native-events
        # The exploratory Apple-SkyLight mode needs its own prefix (the apple-skylight layer): the daemon, its job and the
        # shims are installed there, below, by the same code as for every other mode. Without this the runner would
        # start in a prefix this script never prepared (the cause of a run with no launchservicesd).
        if [[ ${SUGARPLUM_HARNESS_MODE:-} == calculator-apple-skylight ]]; then
            layer=apple-skylight
            prefix=$work/prefix-apple-skylight
        elif [[ ${SUGARPLUM_HARNESS_MODE:-} == paired-mixed ]]; then
            # The same, with the Rust SkyLight installed too, for the app that stays on it.
            layer=mixed-skylight
            prefix=$work/prefix-mixed-skylight
        fi ;;
    paired|calculator|layout-de) runner=native-events; export SUGARPLUM_HARNESS_MODE=$1 ;;
    session) runner=session ;;
    db|icons|dock-launch|desktop)
        layer=finder
        prefix=$work/prefix-apple-$1
        if [[ $1 == desktop ]]; then set -- dock-launch; fi
        runner=dock
        echo "7edf911d454f62118915abd889929affb2b4d4516b26022fadfdaf5ecaac97c9  $stage/apple-lsd/lsd" | sha256sum -c -
        test -s "$stage/apple-lsd/com.apple.lsd.plist" ;;
    finder|finder-folder|finder-browse|menus|menu-perf|dock|lifecycle|bundles)
        layer=finder
        prefix=$work/prefix-apple-lsd-finder
        runner=finder
        if [[ $1 == dock || $1 == lifecycle || $1 == bundles ]]; then runner=dock; fi ;;
    *) exit 2 ;;
esac
attempts=2
if [[ $layer == apple-skylight || $layer == mixed-skylight ]]; then attempts=1; fi
daemon=$stage/apple-lsd/launchservicesd
job=System/Library/LaunchDaemons/com.apple.coreservices.launchservicesd.plist
for file in launchservicesd RunningBoard SkyLight libapple-lsd-shim.dylib; do
    test -s "$stage/apple-lsd/$file" || { echo "Missing $file. Run just vm-stage." >&2; exit 1; }
done
[[ ! -L $prefix ]]
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
# shellcheck source=sugarplum-vm-os-log.sh
source "$stage/sugarplum-vm-os-log.sh"
aqua_prefix_ensure "$layer" "$prefix"
# shellcheck disable=SC2031 # the assembler runs DPREFIX changes in its own process
export DPREFIX=$prefix
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
rb=$prefix/System/Library/PrivateFrameworks/RunningBoard.framework/Versions/A
mkdir -p "$rb"
install -m 0755 "$stage/apple-lsd/RunningBoard" "$rb/RunningBoard"
private=/System/Library/PrivateFrameworks
images=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:$private/RemoteViewServices.framework/Versions/A/RemoteViewServices
images+=:$(paste -sd: "$probe/calculator-boundary-selection.txt")
if [[ -n ${SUGARPLUM_HARNESS_LSD_EXTRA_IMAGES:-} ]]; then images+=:$SUGARPLUM_HARNESS_LSD_EXTRA_IMAGES; fi
# The prefix writes /var/log to var/log, not private/var/log.
errlog=/var/log/apple-launchservicesd.stderr
hostlog=$prefix$errlog
mkdir -p "$prefix/${job%/*}" "$prefix/var/log"
# launchd drops the image list (about 20 KB) from both the job environment and
# its arguments, so a wrapper exports it and execs the daemon under the same pid.
wrapper=/usr/local/libexec/apple-launchservicesd.sh
mkdir -p "$prefix${wrapper%/*}"
install -m 0755 "$stage/apple-lsd/libapple-lsd-shim.dylib" "$prefix${wrapper%/*}/libapple-lsd-shim.dylib"
printf '%s\n' \
    'export DYLD_SHARED_REGION=private' \
    "export DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "export DARLING_DYLD_CACHE_PROBE_IMAGE=$images" \
    'export OBJC_DISABLE_PREOPTIMIZATION=YES' \
    'export DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/local/libexec/libapple-lsd-shim.dylib' \
    "${os_log_env[@]/#/export }" \
    'exec /System/Library/CoreServices/launchservicesd' > "$prefix$wrapper"
python3 -I - "/usr/local/libexec/darling/$job" "$prefix/$job" "$wrapper" "$errlog" <<'PY'
import plistlib, sys
source, target, wrapper, errlog = sys.argv[1:]
with open(source, "rb") as f:
    job = plistlib.load(f)
job["ProgramArguments"] = ["/bin/bash", wrapper]
job["StandardOutPath"] = errlog
job["StandardErrorPath"] = errlog
with open(target, "wb") as f:
    plistlib.dump(job, f)
PY
chmod 644 "$prefix/$job"
rm -f "$hostlog"
install -m 0755 "$daemon" "$prefix/System/Library/CoreServices/launchservicesd"
# The Rust SkyLight overlay goes into every prefix except the apple-skylight one, where Apple's SkyLight is the point.
# There the framework path is Darling's own stock SkyLight (from its root, under the prefix): launchservicesd reaches it
# only as a link-time dependency of CoreGraphics (RunningBoardServices -> BaseBoard -> CoreGraphics -> SkyLight) and
# calls nothing in it.
if [[ $layer != apple-skylight ]]; then
    install -m 0755 "$stage/apple-lsd/SkyLight" "$prefix/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight"
fi
# Fail loudly when what the runner is about to launch an app against is not there.
for file in "$job" System/Library/CoreServices/launchservicesd "${wrapper#/}" "usr/local/libexec/libapple-lsd-shim.dylib" \
    System/Library/PrivateFrameworks/RunningBoard.framework/Versions/A/RunningBoard; do
    [[ -s $prefix/$file ]] || { echo "ERROR: $prefix/$file is missing after the install; refusing to run" >&2; exit 1; }
done
if [[ $layer == apple-skylight ]]; then aqua_prefix_skylight_expect "$prefix" || exit 1; fi
if [[ $runner == session ]]; then exit 0; fi
if [[ $runner != native-events ]]; then
    if [[ $1 == db || $1 == icons || $1 == dock-launch ]]; then
        # Use Big Sur's system job and the same cache selection as the process manager.
        mkdir -p "$prefix/usr/libexec"
        install -m 0755 "$stage/apple-lsd/lsd" "$prefix/usr/libexec/lsd"
        install -m 0755 "$stage/apple-lsd/libapple-db-shim.dylib" "$prefix/usr/local/libexec/"
        dbwrapper=/usr/local/libexec/apple-db.sh
        sed '$d' "$prefix$wrapper" > "$prefix$dbwrapper"
        # +[_LSDefaults userContainerURL] checks this before calling _dirhelper.
        mkdir -p "$prefix/var/db/aqua-lsd"
        # Big Sur __user_local_dirname(0, 0, ...) on the configured VM.
        # Darwin's vault creation operation returns ENOTSUP on this prefix.
        # Use a private ordinary directory for this isolated test database.
        vault=$prefix/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/0/com.apple.LaunchServices.dv
        [[ $(realpath -m "$vault") == "$vault" ]]
        (umask 077; mkdir -p "$vault")
        cat >> "$prefix$dbwrapper" <<'SH'
export DYLD_INSERT_LIBRARIES=$DYLD_INSERT_LIBRARIES:/usr/local/libexec/libapple-db-shim.dylib
export LS_DATABASE_DIR=/var/db/aqua-lsd
exec /usr/libexec/lsd runAsRoot
SH
        rm -f "$prefix/var/log/apple-db.stderr"
        python3 -I - "$stage/apple-lsd/com.apple.lsd.plist" "$prefix/${job%/*}/com.apple.lsd.plist" "$dbwrapper" <<'PY'
import plistlib, sys
source, target, wrapper = sys.argv[1:]
with open(source, "rb") as f:
    job = plistlib.load(f)
assert job["Label"] == "com.apple.lsd" and job["ProgramArguments"] == ["/usr/libexec/lsd", "runAsRoot"]
job["ProgramArguments"] = ["/bin/bash", wrapper]
job["StandardOutPath"] = job["StandardErrorPath"] = "/var/log/apple-db.stderr"
with open(target, "wb") as f:
    plistlib.dump(job, f)
PY
        chmod 644 "$prefix/${job%/*}/com.apple.lsd.plist"
        if [[ $1 == icons || $1 == dock-launch ]]; then
            bash "$stage/sugarplum-vm-icons.sh" "$prefix$wrapper"
            if [[ $1 == dock-launch ]]; then
                test -s "$stage/apple-lsd/libapple-dock-prefs-shim.dylib"
                install -m 0755 "$stage/apple-lsd/libapple-dock-prefs-shim.dylib" "$prefix/usr/local/libexec/libapple-dock-prefs-shim.dylib"
                test -s "$stage/apple-lsd/sugarplum-runningboardd"
                install -m 0755 "$stage/apple-lsd/sugarplum-runningboardd" "$prefix/usr/local/libexec/sugarplum-runningboardd"
                rm -f "$prefix/var/log/apple-runningboardd.stderr"
                python3 -I - /usr/local/libexec/darling/System/Library/LaunchDaemons/com.apple.runningboard.plist "$prefix/System/Library/LaunchDaemons/com.apple.runningboard.plist" <<'PY'
import plistlib, sys
source, target = sys.argv[1:]
with open(source, "rb") as f:
    job = plistlib.load(f)
assert job["Label"] == "com.apple.runningboard"
job.pop("Program", None)
job["ProgramArguments"] = ["/usr/local/libexec/sugarplum-runningboardd"]
job["UserName"] = "alp"
job["StandardOutPath"] = job["StandardErrorPath"] = "/var/log/apple-runningboardd.stderr"
with open(target, "wb") as f:
    plistlib.dump(job, f)
PY
                chmod 644 "$prefix/System/Library/LaunchDaemons/com.apple.runningboard.plist"
            fi
        fi
    fi
    if [[ $1 == bundles || $1 == db || $1 == icons || $1 == dock-launch ]]; then
        # Dock resolves application URLs inside the prefix. Never overwrite
        # an existing bundle or follow a symlink into another installation.
        apps=$prefix/System/Applications
        [[ ! -L $prefix/System && ! -L $apps ]]
        mkdir -p "$apps"
        for src in "$stage/media/20G1443/root/System/Applications/Calculator.app" "$stage/textedit/TextEdit.app"; do
            dest=$apps/${src##*/}
            [[ ! -L $dest ]]
            if [[ ! -e $dest ]]; then cp -a "$src" "$dest"; fi
            diff -qr --no-dereference "$src" "$dest"
        done
        if [[ $1 == dock-launch ]]; then
            chmod 0755 "$apps/Calculator.app/Contents/MacOS/Calculator" "$apps/TextEdit.app/Contents/MacOS/TextEdit"
        fi
    fi
    if [[ $prefix == "$work/prefix-apple-desktop" ]]; then exit 0; fi
    exec bash "$stage/sugarplum-vm-$runner.sh" --apple-lsd "$1"
fi
marker=$(mktemp)
status=0
SUGARPLUM_HARNESS_MODE=${SUGARPLUM_HARNESS_MODE:-calculator} \
    SUGARPLUM_HARNESS_NATIVE_EVENTS_ARTIFACTS=$stage/apple-lsd \
    SUGARPLUM_HARNESS_NATIVE_EVENTS_BACKUP=$work/backup-apple-lsd \
    SUGARPLUM_HARNESS_ATTEMPTS=${SUGARPLUM_HARNESS_ATTEMPTS:-$attempts} \
    bash "$stage/sugarplum-vm-native-events.sh" || status=$?
logs=$(find "$work/logs" -maxdepth 1 -type d -name 'native-events-*' -newer "$marker" | sort | tail -1)
rm -f "$marker"
if [[ -n $logs && -f $hostlog ]]; then cp "$hostlog" "$logs/apple-lsd.stderr"; fi
echo "APPLE_LSD status=$status logs=$logs"
exit "$status"
