#!/usr/bin/env bash
# Experiment: run native events or Finder/menus/Dock against Apple's own Big Sur
# launchservicesd instead of ours. Uses copies of Calculator or Finder
# (prefix-apple-lsd or prefix-apple-lsd-finder, made on first use). Runs from
# ~/aqua4darling-work/stage with a thinned x86_64 daemon at
# stage/apple-lsd/launchservicesd and stage/apple-lsd/RunningBoard, an empty
# dylib with RunningBoard's install name (the daemon imports nothing from it, and
# Apple's needs launchd SPI that Darling lacks), built on the Mac from an empty
# source with -dynamiclib -install_name
# /System/Library/PrivateFrameworks/RunningBoard.framework/Versions/A/RunningBoard
# -compatibility_version 1.0.0 -current_version 505.100.9 and the flags below, plus
# stage/apple-lsd/libapple-lsd-shim.dylib built from apple-lsd-shim.c. A SkyLight
# placed in stage/apple-lsd is installed into the experiment prefix only. Build
# the shim with:
#   clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -dynamiclib \
#     -fblocks -install_name /usr/local/libexec/libapple-lsd-shim.dylib apple-lsd-shim.c -lbsm
# The daemon's stderr, including the shim's request trace, goes to the run logs
# as apple-lsd.stderr. A4D_HARNESS_MODE picks another native events mode
# (default calculator). A4D_HARNESS_LSD_EXTRA_IMAGES appends colon-separated shared
# cache images to the daemon's list. The db mode uses prefix-apple-db and also
# needs stage/apple-lsd/{lsd,com.apple.lsd.plist} from Big Sur's system job.
set -Eeuo pipefail
umask 022
work=$HOME/aqua4darling-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
base=$work/prefix-calculator-vm
prefix=$work/prefix-apple-lsd
case ${1:-native-events} in
    native-events|paired|calculator) runner=native-events ;;
    db|icons)
        base=$work/prefix-finder-diag
        prefix=$work/prefix-apple-db
        if [[ $1 == icons ]]; then
            base=$prefix
            prefix=$work/prefix-apple-icons
            test -d "$base"
        fi
        runner=dock
        echo "7edf911d454f62118915abd889929affb2b4d4516b26022fadfdaf5ecaac97c9  $stage/apple-lsd/lsd" | sha256sum -c -
        test -s "$stage/apple-lsd/com.apple.lsd.plist" ;;
    finder-browse|menus|dock|lifecycle|bundles)
        base=$work/prefix-finder-diag
        prefix=$work/prefix-apple-lsd-finder
        runner=finder
        if [[ $1 == dock || $1 == lifecycle || $1 == bundles ]]; then runner=dock; fi ;;
    *) exit 2 ;;
esac
daemon=$stage/apple-lsd/launchservicesd
job=System/Library/LaunchDaemons/com.apple.coreservices.launchservicesd.plist
test -f "$daemon"
test -f "$stage/apple-lsd/RunningBoard"
if [[ ! -d $prefix ]]; then
    echo "Copying $base to $prefix"
    DPREFIX=$base timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
    copy=$(mktemp -d "$prefix.XXXXXX")
    if [[ ${1:-} == icons ]]; then
        # Keep checkpoint 82's database and bundles, skip multi-GB historical logs.
        tar -C "$base" --exclude='./var/log/*' -cf - . | tar -C "$copy" -xpf -
    else
        cp -a "$base/." "$copy/"
    fi
    mv -T "$copy" "$prefix"
fi
export DPREFIX=$prefix
export A4D_SKYLIGHT_APPLE_LSD=1
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
rb=$prefix/System/Library/PrivateFrameworks/RunningBoard.framework/Versions/A
mkdir -p "$rb"
install -m 0755 "$stage/apple-lsd/RunningBoard" "$rb/RunningBoard"
private=/System/Library/PrivateFrameworks
images=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:$private/RemoteViewServices.framework/Versions/A/RemoteViewServices
images+=:$(paste -sd: "$probe/calculator-boundary-selection.txt")
if [[ -n ${A4D_HARNESS_LSD_EXTRA_IMAGES:-} ]]; then images+=:$A4D_HARNESS_LSD_EXTRA_IMAGES; fi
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
if [[ $runner != native-events ]]; then
    install -m 0755 "$daemon" "$prefix/System/Library/CoreServices/launchservicesd"
    install -m 0755 "$stage/apple-lsd/SkyLight" "$prefix/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight"
    if [[ $1 == db || $1 == icons ]]; then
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
        if [[ $1 == icons ]]; then
            bash "$stage/aqua-vm-icons.sh" "$prefix$wrapper"
        fi
    fi
    if [[ $1 == bundles || $1 == db || $1 == icons ]]; then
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
    fi
    exec bash "$stage/aqua-vm-$runner.sh" --apple-lsd "$1"
fi
marker=$(mktemp)
status=0
A4D_HARNESS_MODE=${A4D_HARNESS_MODE:-calculator} \
    A4D_HARNESS_NATIVE_EVENTS_ARTIFACTS=$stage/apple-lsd \
    A4D_HARNESS_NATIVE_EVENTS_BACKUP=$work/backup-apple-lsd \
    A4D_HARNESS_ATTEMPTS=${A4D_HARNESS_ATTEMPTS:-2} \
    bash "$stage/aqua-vm-native-events.sh" || status=$?
logs=$(find "$work/logs" -maxdepth 1 -type d -name 'native-events-*' -newer "$marker" | sort | tail -1)
rm -f "$marker"
if [[ -n $logs && -f $hostlog ]]; then cp "$hostlog" "$logs/apple-lsd.stderr"; fi
echo "APPLE_LSD status=$status logs=$logs"
exit "$status"
