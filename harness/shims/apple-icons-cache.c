#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

// Keep Dock and its user agent on the same prefix-local cache when
// the Darwin user cache lookup fails on the VM.
static size_t cache_path(int key, char *buf, size_t len) {
    size_t result = confstr(key, buf, len);
    if (result || key != _CS_DARWIN_USER_CACHE_DIR || errno != EIO)
        return result;
    static const char path[] = "/var/db/aqua-icon-cache/";
    if (access(path, R_OK | X_OK)) return 0;
    fprintf(stderr, "[icons] cache directory %s after EIO\n", path);
    if (len) strlcpy(buf, path, len);
    return sizeof(path);
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } interpose[] = {
    {(const void *)cache_path, (const void *)confstr},
};
