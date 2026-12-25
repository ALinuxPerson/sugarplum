#!/usr/bin/env bash
# Sourced by the runners that compare a region of a desktop screenshot with recorded pixels (sugarplum-vm-native-events.sh,
# sugarplum-vm-menus.sh, and through that sugarplum-vm-desktop-test.sh). Requires $logs from the runner, and ImageMagick's `identify` and `convert` on the VM.
#   desktop_scale PNG                        1 for a 1280x800 screenshot, 2 for a 2560x1600 one; any other size is an error
#   desktop_crop SCALE WxH+X+Y               the ImageMagick crop of a region in points
#   check_region IMAGE WxH+X+Y SHA1X SHA2X   compare the region of $logs/IMAGE.png with the reference of its scale, and print
#                                            the actual hash
#   pixel_report_exit                        for the runner's EXIT trap, with SUGARPLUM_HARNESS_PIXEL_REPORT=1
# shellcheck disable=SC2154  # $logs comes from the sourcing runner

# The desktop screenshot is in backing pixels. All crop arguments are points.
desktop_scale() {
    local dimensions
    dimensions=$(timeout 5 identify -format '%wx%h' "$1") || return 1
    case $dimensions in
        1280x800) echo 1 ;;
        2560x1600) echo 2 ;;
        *) echo "Unexpected desktop size $dimensions" >&2; return 1 ;;
    esac
}

desktop_crop() {
    local scale=$1
    [[ $2 =~ ^([0-9]+)x([0-9]+)\+([0-9]+)\+([0-9]+)$ ]] || return 1
    printf '%dx%d+%d+%d' "$((BASH_REMATCH[1]*scale))" "$((BASH_REMATCH[2]*scale))" \
        "$((BASH_REMATCH[3]*scale))" "$((BASH_REMATCH[4]*scale))"
}

# SHA-256 of raw RGBA crops at 1x and 2x, respectively. Each scale
# rasterizes glyphs independently. Avoid the cursor and caret.
check_region() {
    local image=$1 region=$2 expected=$3 actual scale
    scale=$(desktop_scale "$logs/$image.png") || return 1
    if ((scale == 2)); then expected=${4:?missing 2x reference for $image}; fi
    region=$(desktop_crop "$scale" "$region") || return 1
    actual=$(timeout 5 convert "$logs/$image.png" -crop "$region" -depth 8 rgba:- | sha256sum)
    echo "$image $region $actual"
    if [[ ${actual%% *} != "$expected" ]]; then
        echo "Unexpected pixels in $image $region, expected $expected, got ${actual%% *}" >&2
        # SUGARPLUM_HARNESS_PIXEL_REPORT=1: keep going and count it, so one run reports every mismatch. The
        # runner that sets up pixel_report_exit fails at its end.
        if [[ ${SUGARPLUM_HARNESS_PIXEL_REPORT:-} == 1 ]]; then
            pixel_mismatches=$((pixel_mismatches + 1))
            return 0
        fi
        return 1
    fi
}
pixel_mismatches=0
# For a runner's EXIT trap: with SUGARPLUM_HARNESS_PIXEL_REPORT=1 a run that otherwise passed fails here if any pixel check did not match.
pixel_report_exit() {
    local status=$?
    if ((status == 0 && pixel_mismatches > 0)); then
        echo "$pixel_mismatches pixel checks did not match (SUGARPLUM_HARNESS_PIXEL_REPORT=1)" >&2
        exit 1
    fi
}
