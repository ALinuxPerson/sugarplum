#!/usr/bin/env bash
# Build the test programs that the VM runs into OUT (dist/probes): the Mach memory-entry probe, the SkyLight client, and
# Finder's freadlink and service checks. Fails if one has chained fixups, which Darling's dyld cannot load.
set -Eeuo pipefail
[[ $# -eq 1 && -n $1 ]] || { echo "Usage: $0 OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
out=$(cd "$1" && pwd)
clang_bin=/Library/Developer/CommandLineTools/usr/bin/clang
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk
export TMPDIR=/tmp

programs=("$out"/{memory-entry-probe,skylight-client-probe,freadlink-probe,finder-services-probe})
rm -f "${programs[@]}"

flags=(-arch x86_64 -mmacosx-version-min=11.0 -isysroot "$sdk_dir" -O2 -Wall "-Wl,-no_fixup_chains")
# Two processes that share Mach memory entries, run by `just vm-test memory-entry`.
"$clang_bin" "${flags[@]}" -o "$out/memory-entry-probe" "$here/memory_entry_probe.c"
# The test client for Apple's SkyLight, run by `just vm-test mach-relay`: dlopens SkyLight, links no framework.
"$clang_bin" "${flags[@]}" -o "$out/skylight-client-probe" "$here/skylight-client-probe.c"
# Run by sugarplum-vm-finder.sh and sugarplum-vm-finder-services.sh.
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains \
    "$here/finder_freadlink_probe.c" -o "$out/freadlink-probe"
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains \
    "$here/finder_services_probe.c" -framework IOKit -o "$out/finder-services-probe"

for program in "${programs[@]}"; do
    load_commands=$(/Library/Developer/CommandLineTools/usr/bin/otool -l "$program")
    [[ $load_commands == *LC_DYLD_INFO_ONLY* && $load_commands != *LC_DYLD_CHAINED_FIXUPS* ]] ||
        { echo "ERROR: LC_DYLD_CHAINED_FIXUPS present or LC_DYLD_INFO_ONLY missing in $program" >&2; exit 1; }
done
