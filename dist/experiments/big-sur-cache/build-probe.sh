#!/usr/bin/env bash
set -Eeuo pipefail
src=/work/darling/src/external/dyld
out=/out
file=src/dyld2.cpp
runtime=dyld3/SharedCacheRuntime.cpp
cd "$src"
test "$(git rev-parse HEAD)" = 5e30a5f48a7423220ac54dcdaeed912ac1019fb9
git diff --quiet -- "$file" "$runtime"
backup=$(mktemp /tmp/aqua4darling-dyld2.XXXXXX)
runtime_backup=$(mktemp /tmp/aqua4darling-cache-runtime.XXXXXX)
cp -p "$file" "$backup"
cp -p "$runtime" "$runtime_backup"
# Give restored sources a fresh mtime so a subsequent stock build relinks dyld.
trap 'cp "$backup" "$file"; cp "$runtime_backup" "$runtime"' EXIT
python3 - "$file" <<'PY'
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
source = path.read_text()
replacements = [
    (
        "static const char*\t\t\t\t\tsSharedCacheOverrideDir;",
        """static const char*\t\t\t\t\tsSharedCacheOverrideDir;
#if defined(DARLING) && __x86_64__
static const char* sDarlingCacheProbeImages;

static bool darlingCacheProbeSelects(const char* path)
{
    const size_t pathLength = strlen(path);
    for (const char* image = sDarlingCacheProbeImages; image;) {
        const char* separator = strchr(image, ':');
        const size_t length = separator ? static_cast<size_t>(separator - image) : strlen(image);
        if ( length == pathLength && memcmp(image, path, length) == 0 )
            return true;
        image = separator ? separator + 1 : nullptr;
    }
    return false;
}
#endif""",
    ),
    (
        "if ( findSharedCacheImage() ) {\n\t\t// see if this image",
        """if (
#if defined(DARLING) && __x86_64__
         (!sDarlingCacheProbeImages || darlingCacheProbeSelects(path)) &&
#endif
         findSharedCacheImage() ) {
        // see if this image""",
    ),
    (
        "\t\tif ( useCache ) {\n\t\t\tconst dyld3::MachOFile* cacheDylibMH",
        """#if defined(DARLING) && __x86_64__
        if ( sDarlingCacheProbeImages )
            useCache = true;
#endif
        if ( useCache ) {
            const dyld3::MachOFile* cacheDylibMH""",
    ),
    (
        "#endif // !DARLING\n\n#if !TARGET_OS_SIMULATOR && !defined(DARLING)\n\tif ( getpid() == 1 ) {",
        """#elif __x86_64__
    // Opt-in probe for selected dylibs from a user-supplied Intel cache.
    const char* probeImages = _simple_getenv(envp, "DARLING_DYLD_CACHE_PROBE_IMAGE");
    if ( !issetugid() && probeImages && probeImages[0] == '/' && sSharedCacheOverrideDir &&
         gLinkContext.sharedRegionMode == ImageLoader::kUsePrivateSharedRegion ) {
        checkSharedRegionDisable((dyld3::MachOLoaded*)mainExecutableMH, mainExecutableSlide);
        if ( gLinkContext.sharedRegionMode == ImageLoader::kUsePrivateSharedRegion ) {
            mapSharedCache(mainExecutableSlide);
            if ( sSharedCacheLoadInfo.loadAddress == nullptr ) {
                const char* reason = sSharedCacheLoadInfo.errorMessage;
                halt(dyld::mkstringf("Darling Intel cache probe: %s", reason ? reason : "mapping failed"));
            }
            sDarlingCacheProbeImages = probeImages;
            sClosureMode = ClosureMode::Off;
            dyld::log("Darling Intel cache probe: mapped %s, selecting %s\\n",
                      sSharedCacheLoadInfo.path, sDarlingCacheProbeImages);
        }
    }
#endif // !DARLING

#if !TARGET_OS_SIMULATOR && !defined(DARLING)
    if ( getpid() == 1 ) {""",
    ),
]
for old, new in replacements:
    if source.count(old) != 1:
        raise SystemExit(f"Expected one source match: {old}")
    source = source.replace(old, new)
path.write_text(source)
PY
if [[ ${1:-} == --verify-pinned-cache ]]; then
    python3 - "$runtime" <<'PY'
import pathlib
import sys

path = pathlib.Path(sys.argv[1])
source = path.read_text()
needle = 'static bool preflightCacheFile(const SharedCacheOptions& options, SharedCacheLoadInfo* results, CacheInfo* info)'
verification = '''#if defined(DARLING) && __x86_64__
// The experimental loader accepts only this pinned Intel Big Sur cache when
// Darling's Mach-O signature verifier cannot report coverage for a raw cache.
// Verifies exact file size, magic, and embedded 16-byte cache UUID
// (189a6052-c484-3fd5-80ef-60e6747735c8) instead of re-hashing 2.45 GB on
// every launch.
static bool matchesPinnedIntelCache(const dyld_cache_header& header, size_t length)
{
    static const char expectedMagic[16] = "dyld_v1  x86_64";
    static const uint8_t expectedUuid[16] = {
        0x18, 0x9a, 0x60, 0x52, 0xc4, 0x84, 0x3f, 0xd5,
        0x80, 0xef, 0x60, 0xe6, 0x74, 0x77, 0x35, 0xc8
    };
    const bool matches = (length == 2449473536ULL)
        && (memcmp(header.magic, expectedMagic, sizeof(expectedMagic)) == 0)
        && (memcmp(header.uuid, expectedUuid, sizeof(expectedUuid)) == 0);
    dyld::log("Darling Intel cache probe: pinned UUID/size %s\\n", matches ? "matched" : "mismatched");
    return matches;
}
#endif

'''
signature_check = 'if ( codeSignedLength < cache->header.codeSignatureOffset ) {'
if source.count(needle) != 1 or source.count(signature_check) != 1:
    raise SystemExit('Unexpected shared cache preflight source')
source = source.replace(needle, verification + needle)
source = source.replace(signature_check, '''bool coversCache = codeSignedLength >= cache->header.codeSignatureOffset;
#if defined(DARLING) && __x86_64__
    if ( !coversCache && codeSignedLength == 0 && options.forcePrivate && options.cacheDirOverride )
        coversCache = matchesPinnedIntelCache(cache->header, cacheFileLength);
#endif
    if ( !coversCache ) {''')

# Reserve only the addresses the mappings actually occupy. Big Sur's nominal
# region includes unused addresses above the 47-bit Linux user-space limit.
reservation = 'DarlingCacheReservation reservation;\n    if ( !valid || !reservation.acquire(destination, length) ) {'
if source.count(reservation) != 1:
    raise SystemExit('Unexpected shared cache reservation source')
source = source.replace(reservation, '''uint64_t reservationLength = length;
#if __x86_64__
    if ( valid ) {
        reservationLength = 0;
        for (uint32_t i = 0; i < info.mappingsCount; ++i) {
            const uint64_t end = info.mappings[i].sms_address - destination + info.mappings[i].sms_size;
            if ( end > reservationLength )
                reservationLength = end;
        }
    }
    dyld::log("Darling Intel cache probe: reserving 0x%llx bytes at 0x%llx\\n", reservationLength, destination);
#endif
    DarlingCacheReservation reservation;
    if ( !valid || !reservation.acquire(destination, reservationLength) ) {''')
source = source.replace('    // Change __DATA_CONST to read-write for this block', '''#if defined(DARLING) && __x86_64__
    dyld::log("Darling Intel cache probe: mapped cache segments, preparing rebase\\n");
#endif
    // Change __DATA_CONST to read-write for this block''')
source = source.replace('        success &= rebaseDataPages(options.verbose, slideInfoHeader, mappingPagesStart, info.sharedRegionStart, results);', '''#if defined(DARLING) && __x86_64__
        dyld::log("Darling Intel cache probe: rebasing mapping %d (slide-info v%u)\\n", i, slideInfoHeader->version);
#endif
        success &= rebaseDataPages(options.verbose, slideInfoHeader, mappingPagesStart, info.sharedRegionStart, results);''')
path.write_text(source)
PY
fi
git diff -- "$file" "$runtime" > "$out/cache-probe${1:+-verified}.patch"
cmake --build /work/build -j 8 --target system_loader
output=$(find /work/build/src/external/dyld -type f -name dyld -print -quit)
test -n "$output"
cp "$output" "$out/dyld-cache-probe"
file "$out/dyld-cache-probe"
grep -aqF 'DARLING_DYLD_CACHE_PROBE_IMAGE' "$out/dyld-cache-probe"
