#!/usr/bin/env bash
# Configure Apple's process manager for native events, SDDM, Finder and Dock.
# build-apple-lsd.sh stages the daemon, RunningBoard, SkyLight and the shim.
# The session case prepares its prefix without starting a second compositor.
set -Eeuo pipefail
umask 022
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
base=$work/prefix-calculator-vm
prefix=$work/prefix-apple-session
case ${1:-native-events} in
    native-events) runner=native-events ;;
    paired|calculator|layout-de) runner=native-events; export SUGARPLUM_HARNESS_MODE=$1 ;;
    session) runner=session ;;
    db|icons|dock-launch|desktop)
        base=$work/prefix-finder-diag
        prefix=$work/prefix-apple-db
        if [[ $1 == icons ]]; then
            base=$prefix
            prefix=$work/prefix-apple-icons
            test -d "$base"
        elif [[ $1 == dock-launch ]]; then
            base=$work/prefix-apple-icons
            prefix=$work/prefix-apple-dock-launch
            test -d "$base"
        elif [[ $1 == desktop ]]; then
            base=$work/prefix-apple-dock-launch
            prefix=$work/prefix-apple-desktop
            set -- dock-launch
            test -d "$base"
        fi
        runner=dock
        echo "7edf911d454f62118915abd889929affb2b4d4516b26022fadfdaf5ecaac97c9  $stage/apple-lsd/lsd" | sha256sum -c -
        test -s "$stage/apple-lsd/com.apple.lsd.plist" ;;
    finder|finder-folder|finder-browse|menus|menu-perf|dock|lifecycle|bundles)
        base=$work/prefix-finder-diag
        prefix=$work/prefix-apple-lsd-finder
        runner=finder
        if [[ $1 == dock || $1 == lifecycle || $1 == bundles ]]; then runner=dock; fi ;;
    *) exit 2 ;;
esac
daemon=$stage/apple-lsd/launchservicesd
job=System/Library/LaunchDaemons/com.apple.coreservices.launchservicesd.plist
for file in launchservicesd RunningBoard SkyLight libapple-lsd-shim.dylib; do
    test -s "$stage/apple-lsd/$file" || { echo "Missing $file. Run just vm-stage." >&2; exit 1; }
done
[[ ! -L $prefix ]]
if [[ ! -d $prefix ]]; then
    echo "Preparing $prefix from $base" >&2
    test -d "$base"
    copy=$(mktemp -d "$prefix.XXXXXX")
    if [[ $runner == native-events || $runner == session ]]; then
        # Darling requires an empty directory on its first boot.
        (
            export DPREFIX=$copy
            stock=/usr/local/libexec/darling/usr/lib/dyld
            before=$(stat -c %y "$stock")
            trap 'timeout -k 2 10 darling shutdown </dev/null || true' EXIT
            timeout -k 3 30 darling shell uname -a </dev/null
            # Host certificate import continues after the first shell returns.
            # An early shutdown can strand certsIndex.data.<pid> on the next boot.
            anchors=$copy/System/Library/Security/Certificates.bundle/Contents/Resources
            for ((i=0; i<100; i++)); do
                if [[ -s $anchors/certsIndex.data && -s $anchors/certsTable.data && -s $copy/Library/Keychains/System.keychain ]]; then break; fi
                sleep .2
            done
            test -s "$anchors/certsIndex.data" && test -s "$anchors/certsTable.data" || {
                echo 'Darling host certificate import did not finish' >&2
                exit 1
            }
            timeout -k 2 10 darling shutdown </dev/null
            trap - EXIT
            after=$(stat -c %y "$stock")
            echo "Initialized $copy stock dyld before=$before after=$after"
            [[ $before == "$after" ]]
        ) >&2
        # Only immutable Big Sur resources and compatibility binaries. Darling
        # creates accounts, preferences, caches and launchd state on first boot.
        (cd "$base" && cp -a --parents System/Library/{ColorSync,Fonts,Frameworks,"Keyboard Layouts",PrivateFrameworks,CoreServices/SystemAppearance.bundle} \
            usr/share/icu usr/lib/{libdarling_crash_trace.dylib,system/libsystem_eligibility.dylib} "$copy/")
        install -D -m 0755 "$probe/dyld-cache-probe" "$copy/usr/lib/dyld"
        install -D -m 0755 "$stage/iokitd-patched" "$copy/usr/sbin/iokitd"
        install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$copy/usr/lib/"
    else
        DPREFIX=$base timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
        tar -C "$base" --exclude='./var/log/*' -cf - . | tar -C "$copy" -xpf -
    fi
    mv -T "$copy" "$prefix"
fi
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
install -m 0755 "$stage/apple-lsd/SkyLight" "$prefix/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight"
if [[ $runner == session ]]; then exit 0; fi
if [[ $runner != native-events ]]; then
    if [[ $1 == db || $1 == icons || $1 == dock-launch ]]; then
        # Use Big Sur's system job and the same cache selection as the process manager.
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
    SUGARPLUM_HARNESS_ATTEMPTS=${SUGARPLUM_HARNESS_ATTEMPTS:-2} \
    bash "$stage/sugarplum-vm-native-events.sh" || status=$?
logs=$(find "$work/logs" -maxdepth 1 -type d -name 'native-events-*' -newer "$marker" | sort | tail -1)
rm -f "$marker"
if [[ -n $logs && -f $hostlog ]]; then cp "$hostlog" "$logs/apple-lsd.stderr"; fi
echo "APPLE_LSD status=$status logs=$logs"
exit "$status"
