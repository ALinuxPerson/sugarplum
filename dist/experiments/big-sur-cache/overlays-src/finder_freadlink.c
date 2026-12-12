/* Big Sur syscall 551 for Finder's x86_64 Darling prefix only. */
#include <errno.h>
#include <limits.h>
#include <unistd.h>

ssize_t freadlink(int fd, char *restrict buffer, size_t size) {
    /* Darling maps O_SYMLINK to Linux O_PATH | O_NOFOLLOW, but its
     * readlinkat expands the empty path through vchroot. Keep the fd
     * intact, even after unlink, using Linux x86_64 readlinkat directly.
     * Never deploy this overlay on Darwin. */
    if (fd < 0 || size > INT_MAX) {
        errno = fd < 0 ? EBADF : EINVAL;
        return -1;
    }
    register long count __asm__("r10") = (long)size;
    long result;
    __asm__ volatile("syscall"
                     : "=a"(result)
                     : "a"(267L), "D"((long)fd), "S"(""), "d"(buffer), "r"(count)
                     : "rcx", "r11", "memory", "cc");
    if (result >= 0)
        return result;
    /* Linux ENOENT for empty-path readlinkat on a non-link. */
    switch (-result) {
        case 2: case 22: errno = EINVAL; break;
        case 9: errno = EBADF; break;
        case 14: errno = EFAULT; break;
        case 4: errno = EINTR; break;
        case 12: errno = ENOMEM; break;
        case 13: errno = EACCES; break;
        default: errno = EIO; break;
    }
    return -1;
}
