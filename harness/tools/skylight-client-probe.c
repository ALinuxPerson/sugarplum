// Test client for goal 27 step 2 (docs/roadmap-backlog.md): loads Apple's own SkyLight, asks it for its main
// connection (which makes it reach WindowServer through the Mach relay) and for that connection's pid.
//
// Usage: skylight-client-probe [--hold-ms N] [--skylight PATH]
//   --hold-ms N     stay connected for N ms after the checks, so a runner can look at the server meanwhile
//   --skylight PATH the image to dlopen (default: the system SkyLight)
//
// Output (one line each): `PROBE cid=<n>`, `PROBE pid rc=<CGError> pid=<n> expected=<getpid()>`, then
// `RESULT PASS|FAIL <why>`. An alarm ends a stuck run with `RESULT FAIL timeout`.
//
// ABIs (Big Sur 20G1443 SkyLight, from its disassembly):
//   int32_t SLSMainConnectionID(void);                        // CGSConnectionID, 0 when there is none
//   int32_t SLSConnectionGetPID(int32_t cid, int32_t *pid);   // CGError, writes the pid on success
#include <dlfcn.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define DEFAULT_SKYLIGHT "/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight"

typedef int32_t (*main_connection_id_fn)(void);
typedef int32_t (*connection_get_pid_fn)(int32_t cid, int32_t *pid);

static void on_alarm(int sig) {
    (void)sig;
    static const char msg[] = "RESULT FAIL timeout\n";
    write(STDOUT_FILENO, msg, sizeof msg - 1);
    _exit(3);
}

static int fail(const char *why) {
    printf("RESULT FAIL %s\n", why);
    return 1;
}

int main(int argc, char **argv) {
    int hold_ms = 0;
    const char *path = DEFAULT_SKYLIGHT;
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "--hold-ms") && i + 1 < argc) hold_ms = atoi(argv[++i]);
        else if (!strcmp(argv[i], "--skylight") && i + 1 < argc) path = argv[++i];
        else {
            fprintf(stderr, "usage: %s [--hold-ms N] [--skylight PATH]\n", argv[0]);
            return 64;
        }
    }
    setvbuf(stdout, NULL, _IOLBF, 0);
    signal(SIGALRM, on_alarm);
    alarm(60 + hold_ms / 1000);

    void *image = dlopen(path, RTLD_NOW);
    if (!image) {
        printf("PROBE dlopen(%s) failed: %s\n", path, dlerror());
        return fail("dlopen");
    }
    printf("PROBE loaded %s\n", path);
    main_connection_id_fn main_connection_id = (main_connection_id_fn)dlsym(image, "SLSMainConnectionID");
    connection_get_pid_fn connection_get_pid = (connection_get_pid_fn)dlsym(image, "SLSConnectionGetPID");
    if (!main_connection_id || !connection_get_pid) {
        printf("PROBE dlsym SLSMainConnectionID=%p SLSConnectionGetPID=%p\n", (void *)main_connection_id,
               (void *)connection_get_pid);
        return fail("dlsym");
    }

    int32_t cid = main_connection_id();
    printf("PROBE cid=%d\n", cid);
    if (cid == 0) return fail("no connection (cid 0)");

    int32_t pid = -1;
    int32_t rc = connection_get_pid(cid, &pid);
    printf("PROBE pid rc=%d pid=%d expected=%d\n", rc, pid, (int)getpid());
    if (rc != 0) return fail("SLSConnectionGetPID returned an error");
    if (pid != (int32_t)getpid()) return fail("the server reports another pid");

    if (hold_ms > 0) {
        printf("PROBE holding %d ms\n", hold_ms);
        usleep((useconds_t)hold_ms * 1000);
    }
    printf("RESULT PASS\n");
    return 0;
}
