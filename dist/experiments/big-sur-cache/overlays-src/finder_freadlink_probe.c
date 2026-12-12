/* Exercise the installed Finder overlay through libSystem's re-export. */
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(void) {
    ssize_t (*call)(int, char *, size_t) = dlsym(RTLD_DEFAULT, "freadlink");
    if (!call) { puts(dlerror()); return 1; }
    char path[] = "/tmp/finder-link.XXXXXX";
    int fd = mkstemp(path);
    if (fd < 0) { perror("mkstemp"); return 1; }
    char buf[32] = {0};
    int regular = call(fd, buf, sizeof buf) == -1 && errno == EINVAL;
    close(fd);
    if (unlink(path) || symlink("target", path)) { perror("symlink"); return 1; }
    fd = open(path, O_SYMLINK);
    if (fd < 0) { perror("open"); unlink(path); return 1; }
    memset(buf, '!', sizeof buf);
    int truncated = call(fd, buf, 3) == 3 && !memcmp(buf, "tar!", 4);
    int full = call(fd, buf, sizeof buf) == 6 && !memcmp(buf, "target!", 7);
    if (unlink(path)) { perror("unlink"); return 1; }
    memset(buf, 0, sizeof buf);
    int detached = call(fd, buf, sizeof buf) == 6 && !memcmp(buf, "target", 6);
    close(fd);
    int invalid = call(fd, buf, sizeof buf) == -1 && errno == EBADF &&
                  call(-1, buf, sizeof buf) == -1 && errno == EBADF;
    printf("regular=%d truncated=%d full=%d detached=%d invalid=%d\n",
           regular, truncated, full, detached, invalid);
    return !(regular && truncated && full && detached && invalid);
}
