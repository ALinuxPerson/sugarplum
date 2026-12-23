#!/usr/bin/env bash
# Offline checks (any host with GNU coreutils) of sugarplum-vm-prefix.sh with a fake darling: the base layer is
# assembled from fake inputs, a second ensure leaves it untouched, a changed input or assembler version rebuilds and
# swaps it (old one removed, no temporary leftovers), a running session or a missing stamp refuses the swap, framework
# links appear, and the stock dyld mtime check holds. The finder layer needs Apple's Finder bytes and is not covered.
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME=$tmp/home work=$tmp/home/sugarplum-work stage=$tmp/home/sugarplum-work/stage
export SUGARPLUM_HARNESS_DARLING_ROOT=$tmp/darling
mkdir -p "$tmp/bin" "$tmp/darling/usr/lib" "$work" "$stage/dist/experiments/big-sur-cache" "$stage/bootstrap" "$work/bootstrap"
echo stock > "$tmp/darling/usr/lib/dyld"
sky_dir=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
mkdir -p "$tmp/darling/$sky_dir"
echo darling-stock-skylight > "$tmp/darling/$sky_dir/SkyLight"
cat > "$tmp/bin/darling" <<'SH'
#!/bin/sh
case $1 in
    shell)
        a=$DPREFIX/System/Library/Security/Certificates.bundle/Contents/Resources
        mkdir -p "$a" "$DPREFIX/Library/Keychains"
        echo x > "$a/certsIndex.data"; echo x > "$a/certsTable.data"; echo x > "$DPREFIX/Library/Keychains/System.keychain" ;;
esac
exit 0
SH
chmod +x "$tmp/bin/darling"
export PATH=$tmp/bin:$PATH
echo probe > "$stage/dist/experiments/big-sur-cache/dyld-cache-probe"
echo iokitd > "$stage/iokitd-patched"
echo archive-hash  x > "$work/bootstrap/a.tar.zst.sha256"
b=$stage/bootstrap
sky=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
mkdir -p "$b/ui/System/Library/Frameworks/AppKit.framework/Versions/C/Resources" "$b/ui/usr/share/icu" \
    "$b/overlays/$sky" "$b/overlays/System/Library/CoreServices" "$b/overlays/usr/lib/system"
echo p > "$b/ui/System/Library/Frameworks/AppKit.framework/Versions/C/Resources/Info.plist"
echo icu > "$b/ui/usr/share/icu/icudt66l.dat"
for f in "$sky/SkyLight" "$sky/SkyLightStock" System/Library/CoreServices/SystemVersion.plist usr/lib/libdarling_crash_trace.dylib usr/lib/libsugarplum-layer-readback.dylib \
    usr/lib/libaqua-app-metadata-test.dylib usr/lib/system/libsystem_eligibility.dylib; do echo "$f" > "$b/overlays/$f"; done
echo ui1 > "$b/ui.sig"; echo ov1 > "$b/overlays.sig"
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$here/sugarplum-vm-prefix.sh"
fail() { echo "FAIL: $*" >&2; exit 1; }
prefix=$work/prefix-test

# The wrapper must prepare the prefix the runner uses: its mode case selects the apple-skylight layer and prefix, and it
# does not install the Rust SkyLight there.
grep -q 'SUGARPLUM_HARNESS_MODE:-} == calculator-apple-skylight' "$here/sugarplum-vm-apple-lsd.sh" || fail 'the wrapper does not map the mode to its layer'
grep -q 'layer=apple-skylight' "$here/sugarplum-vm-apple-lsd.sh" && grep -q 'prefix=$work/prefix-apple-skylight' "$here/sugarplum-vm-apple-lsd.sh" || fail 'the wrapper does not select the prefix'
grep -q 'if \[\[ \$layer != apple-skylight \]\]; then' "$here/sugarplum-vm-apple-lsd.sh" || fail 'the wrapper may install the Rust SkyLight in an apple-skylight prefix'
# What the wrapper chooses for a mode, from its own lines: layer, prefix and start attempts.
# shellcheck disable=SC2034,SC2154 # the eval'd lines read the mode and set the rest
wrapper_choice() {
    (
        SUGARPLUM_HARNESS_MODE=$1
        set -- native-events
        eval "$(sed -n '/^prefix=/,/^esac/p;/^attempts=/,/^if /p' "$here/sugarplum-vm-apple-lsd.sh")"
        echo "$layer ${prefix#"$work"/} $attempts"
    )
}
[[ $(wrapper_choice paired-mixed) == 'mixed-skylight prefix-mixed-skylight 1' ]] || fail "the wrapper on paired-mixed: $(wrapper_choice paired-mixed)"
[[ $(wrapper_choice calculator-apple-skylight) == 'apple-skylight prefix-apple-skylight 1' ]] || fail "the wrapper on calculator-apple-skylight: $(wrapper_choice calculator-apple-skylight)"
[[ $(wrapper_choice paired) == 'base prefix-apple-session 2' ]] || fail "the wrapper on paired: $(wrapper_choice paired)"
# The runner chooses the same layer and prefix, and a Calculator on Apple's SkyLight in those two modes only.
# shellcheck disable=SC2034,SC2154 # the same
runner_choice() {
    (
        mode=$1
        unset DPREFIX
        eval "$(sed -n '/^layer=base/,/^export DPREFIX=/p' "$here/sugarplum-vm-native-events.sh")"
        echo "$layer ${DPREFIX#"$work"/} $default_attempts $apple_calculator"
    )
}
[[ $(runner_choice paired-mixed) == 'mixed-skylight prefix-mixed-skylight 1 1' ]] || fail "the runner on paired-mixed: $(runner_choice paired-mixed)"
[[ $(runner_choice calculator-apple-skylight) == 'apple-skylight prefix-apple-skylight 1 1' ]] || fail "the runner on calculator-apple-skylight: $(runner_choice calculator-apple-skylight)"
[[ $(runner_choice paired) == 'base prefix-calculator-vm 5 0' ]] || fail "the runner on paired: $(runner_choice paired)"
# The apple-skylight layer installs neither the Rust SkyLight nor SkyLightStock (Apple's SkyLight comes from the cache for
# apps, Darling's stock one from its root for what loads it from disk), but everything else of the base layer.
asprefix=$work/prefix-apple-skylight-test
aqua_prefix_ensure apple-skylight "$asprefix" 2>/dev/null
[[ ! -e $asprefix/$sky/SkyLight && ! -e $asprefix/$sky/SkyLightStock ]] || fail 'the apple-skylight layer has a SkyLight file'
[[ -s $asprefix/usr/lib/libdarling_crash_trace.dylib && -x $asprefix/usr/lib/dyld ]] || fail 'the apple-skylight layer lacks the other base files'
[[ -s $asprefix/usr/lib/libsugarplum-layer-readback.dylib ]] || fail 'the apple-skylight layer lacks the readback library'
aqua_prefix_skylight_expect "$asprefix" 2>/dev/null || fail 'the apple-skylight expectation fails on a correct prefix'
mkdir -p "$asprefix/$sky"; echo rust > "$asprefix/$sky/SkyLight"
if aqua_prefix_skylight_expect "$asprefix" 2>/dev/null; then fail 'the expectation accepted our overlay in an apple-skylight prefix'; fi
rm "$asprefix/$sky/SkyLight"
rm "$tmp/darling/$sky_dir/SkyLight"
if aqua_prefix_skylight_expect "$asprefix" 2>/dev/null; then fail 'the expectation accepted a missing Darling stock SkyLight'; fi
echo darling-stock-skylight > "$tmp/darling/$sky_dir/SkyLight"
# A refresh (another ensure) must not add the file either.
aqua_prefix_ensure apple-skylight "$asprefix" 2>/dev/null
[[ ! -e $asprefix/$sky/SkyLight ]] || fail 'ensure installed SkyLight into an apple-skylight prefix'
# The mixed-skylight layer has all of the base layer's overlays and the readback library, and refreshes both kinds.
mixed=$work/prefix-mixed-skylight-test
aqua_prefix_ensure mixed-skylight "$mixed" 2>/dev/null
[[ $(aqua_prefix_status mixed-skylight "$mixed") == ok ]] || fail 'status of a mixed-skylight prefix'
for f in "$sky/SkyLight" "$sky/SkyLightStock" usr/lib/libsugarplum-layer-readback.dylib usr/lib/libdarling_crash_trace.dylib; do
    cmp -s "$b/overlays/$f" "$mixed/$f" || fail "the mixed-skylight layer lacks $f"
    rm "$mixed/$f"
done
aqua_prefix_ensure mixed-skylight "$mixed" 2>/dev/null
[[ -s $mixed/$sky/SkyLight && -s $mixed/usr/lib/libsugarplum-layer-readback.dylib ]] || fail 'ensure did not refresh a mixed-skylight prefix'
if aqua_prefix_skylight_expect "$mixed" 2>/dev/null; then fail 'a mixed-skylight prefix passed for an apple-skylight one'; fi
[[ $(aqua_prefix_status apple-skylight "$mixed" || true) == stale ]] || fail 'the two layers have the same stamp'

[[ $(aqua_prefix_status base "$prefix" || true) == missing ]] || fail 'status of a missing prefix'
aqua_prefix_ensure base "$prefix" 2>/dev/null
[[ $(aqua_prefix_status base "$prefix") == ok ]] || fail 'status after assembly'
fw=$prefix/System/Library/Frameworks/AppKit.framework
[[ -L $fw/Versions/Current && $(readlink "$fw/Versions/Current") == C && $(readlink "$fw/Resources") == Versions/Current/Resources ]] || fail 'framework links'
[[ -x $prefix/usr/lib/dyld && -x $prefix/usr/sbin/iokitd && -s $prefix/$sky/SkyLightStock && -s $prefix/usr/share/icu/icudt66l.dat ]] || fail 'base layer files'
[[ ! -e $prefix/usr/lib/libsugarplum-layer-readback.dylib ]] || fail 'the base layer has the readback library'
[[ $(cat "$prefix/usr/lib/dyld") == probe ]] || fail 'dyld probe installed as usr/lib/dyld'
echo runtime-state > "$prefix/var-log-marker"
inode=$(stat -c %i "$prefix/.sugarplum-prefix")
aqua_prefix_ensure base "$prefix" 2>/dev/null
[[ $(stat -c %i "$prefix/.sugarplum-prefix") == "$inode" && -f $prefix/var-log-marker ]] || fail 'a current prefix was touched'

# An overlay change refreshes that file without rebuilding the prefix; a stamped input change rebuilds it.
dirino=$(stat -c %i "$prefix")
echo new-skylight > "$b/overlays/$sky/SkyLight"
aqua_prefix_ensure base "$prefix" 2>/dev/null
[[ $(cat "$prefix/$sky/SkyLight") == new-skylight && -f $prefix/var-log-marker && $(stat -c %i "$prefix") == "$dirino" \
    && $(stat -c %i "$prefix/.sugarplum-prefix") == "$inode" && $(aqua_prefix_status base "$prefix") == ok ]] || fail 'overlay change rebuilt the prefix or was not refreshed'
for f in "$prefix/$sky"/*.new.*; do [[ ! -e $f ]] || fail 'temporary overlay file left'; done
mkdir -p "$work/session"; sleep 30 & spid=$!; echo "$spid" > "$work/session/windowserver.pid"
echo busy-skylight > "$b/overlays/$sky/SkyLight"
if aqua_prefix_ensure base "$prefix" 2>/dev/null; then fail 'refreshed an overlay while a session runs'; fi
[[ $(cat "$prefix/$sky/SkyLight") == new-skylight ]] || fail 'refused refresh changed the file'
kill "$spid"; rm -f "$work/session/windowserver.pid"
aqua_prefix_ensure base "$prefix" 2>/dev/null
[[ $(cat "$prefix/$sky/SkyLight") == busy-skylight ]] || fail 'overlay refresh after the session'
echo ui2 > "$b/ui.sig"
mkdir -p "$work/session"; sleep 30 & spid=$!; echo "$spid" > "$work/session/windowserver.pid"
if aqua_prefix_ensure base "$prefix" 2>/dev/null; then fail 'rebuilt while a session runs'; fi
[[ -f $prefix/var-log-marker ]] || fail 'refused rebuild changed the prefix'
kill "$spid"; rm -f "$work/session/windowserver.pid"
aqua_prefix_ensure base "$prefix" 2>/dev/null
[[ ! -e $prefix/var-log-marker && $(aqua_prefix_status base "$prefix") == ok ]] || fail 'stale prefix was not swapped'
[[ -z $(ls -d "$work"/prefix-test.* 2>/dev/null) ]] || fail 'temporary directories left behind'

echo ui3 > "$b/ui.sig"; rm "$prefix/.sugarplum-prefix"
if aqua_prefix_ensure base "$prefix" 2>/dev/null; then fail 'touched an unstamped prefix'; fi
[[ $(aqua_prefix_status base "$prefix" || true) == unstamped ]] || fail 'unstamped status'
rm -rf "$prefix"
echo wrong > "$b/overlays/usr/lib/libdarling_crash_trace.dylib"
chmod 000 "$b/overlays/usr/lib/libdarling_crash_trace.dylib"
if aqua_prefix_ensure base "$prefix" 2>/dev/null; then fail 'a failed assembly was accepted'; fi
chmod 644 "$b/overlays/usr/lib/libdarling_crash_trace.dylib"
[[ ! -e $prefix && -z $(ls -d "$work"/prefix-test.* 2>/dev/null) ]] || fail 'failed assembly left files'
# The apple-skylight layer is the base layer without the SkyLight overlay files, and refreshes only the others.
apple=$work/prefix-apple
aqua_prefix_ensure apple-skylight "$apple" 2>/dev/null
[[ $(aqua_prefix_status apple-skylight "$apple") == ok && -x $apple/usr/lib/dyld && -s $apple/usr/lib/libdarling_crash_trace.dylib ]] \
    || fail 'apple-skylight layer files'
[[ ! -e $apple/$sky/SkyLight && ! -e $apple/$sky/SkyLightStock ]] || fail 'the apple-skylight layer has a SkyLight overlay'
echo new-skylight-2 > "$b/overlays/$sky/SkyLight"
aqua_prefix_ensure apple-skylight "$apple" 2>/dev/null
[[ ! -e $apple/$sky/SkyLight ]] || fail 'a SkyLight overlay change reached the apple-skylight layer'
echo 'prefix assembler tests passed'
