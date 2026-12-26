// Two-process Mach memory-entry probe (goal 27 inventory).
//
// Question: does a memory-entry port sent to another process give both the same pages, and can those pages
// also be a host file that a non-Mach process maps? Real macOS is the control; the Darling run is the point.
//
// Usage: memory_entry_probe [--case NAME] [--file PATH] [--hold-ms N] [--timeout-ms N] [--transport T]
//   cases (default: all, in this order): anon-create anon-region file-region file-late-write readonly
//   --file PATH     host file for file-region / file-late-write (both are skipped without it as a failure: FAIL)
//   --hold-ms N     file-late-write: the child polls N ms for pattern C written into the file by an outside
//                   process; 0 (default) skips the case
//   --timeout-ms N  bound on every message wait (default 10000)
//   --transport T   how the parent hands the child its Mach port: special (default), registered, bootstrap
//
// Output: one `CASE <name> PASS|FAIL|SKIP <detail>` line per case, `INFO ...` lines for outside checkers, then
// `RESULT pass=<n> fail=<n>`. Exit status 0 only if no case failed. Each case spawns a fresh child with
// posix_spawn of this same executable (`--child`), so the child is a real second process after exec.
#pragma clang diagnostic ignored "-Wdeprecated-declarations"

#include <errno.h>
#include <fcntl.h>
#include <mach-o/dyld.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <servers/bootstrap.h>
#include <signal.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef MAP_MEM_NAMED_CREATE
#define MAP_MEM_NAMED_CREATE 0x020000
#endif
#ifndef MAP_MEM_VM_SHARE
#define MAP_MEM_VM_SHARE 0x400000
#endif

extern char **environ;

#define PAGES 4
#define RW (VM_PROT_READ | VM_PROT_WRITE)

static const char PAT_A[] = "SUGARPLUM-MEMENTRY-PATTERN-A";
static const char PAT_B[] = "SUGARPLUM-MEMENTRY-PATTERN-B";
static const char PAT_C[] = "SUGARPLUM-MEMENTRY-PATTERN-C";
#define PAT_LEN (sizeof(PAT_A) - 1)

static size_t g_pg, g_size, g_off_a, g_off_b, g_off_c;

#define HELLO_ID 0x4845
#define CMD_ID 0x4d45
enum op { OP_MAP_RW = 1, OP_READONLY = 2 };
enum transport { T_SPECIAL, T_REGISTERED, T_BOOTSTRAP };

struct opts {
    const char *only, *file, *self, *boot_name;
    int hold_ms, timeout_ms;
    enum transport transport;
};

// ---------------------------------------------------------------- messages

typedef struct {
    mach_msg_header_t head;
    mach_msg_body_t body;
    mach_msg_port_descriptor_t port;
} hello_msg_t;

typedef struct {
    mach_msg_header_t head;
    mach_msg_body_t body;
    mach_msg_port_descriptor_t port;
    uint32_t op;
    uint32_t pad;
    uint64_t size;
} cmd_msg_t;

typedef struct {
    mach_msg_header_t head;
    int32_t phase;
    int32_t status;  // 0 = ok
    char detail[120];
} reply_msg_t;

// The id of the child's reply: the bytes of "RP".
enum { REPLY_ID = 0x5250 };

typedef union {
    mach_msg_header_t head;
    hello_msg_t hello;
    cmd_msg_t cmd;
    reply_msg_t reply;
    char raw[1024];  // room for the trailer
} recv_buf_t;

static int send_port(mach_port_t dest, mach_port_t port, mach_msg_type_name_t how, uint32_t op, uint64_t size,
                     size_t msg_size, int timeout_ms, int is_cmd) {
    cmd_msg_t m;
    memset(&m, 0, sizeof m);
    m.head.msgh_bits = MACH_MSGH_BITS_COMPLEX | MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0);
    m.head.msgh_size = (mach_msg_size_t)msg_size;
    m.head.msgh_remote_port = dest;
    m.head.msgh_id = is_cmd ? CMD_ID : HELLO_ID;
    m.body.msgh_descriptor_count = 1;
    m.port.name = port;
    m.port.disposition = how;
    m.port.type = MACH_MSG_PORT_DESCRIPTOR;
    m.op = op;
    m.size = size;
    return mach_msg(&m.head, MACH_SEND_MSG | MACH_SEND_TIMEOUT, (mach_msg_size_t)msg_size, 0, MACH_PORT_NULL,
                    (mach_msg_timeout_t)timeout_ms, MACH_PORT_NULL);
}

static int send_reply(mach_port_t dest, int phase, int status, const char *fmt, ...) {
    reply_msg_t m;
    memset(&m, 0, sizeof m);
    m.head.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_COPY_SEND, 0);
    m.head.msgh_size = sizeof m;
    m.head.msgh_remote_port = dest;
    m.head.msgh_id = REPLY_ID;
    m.phase = phase;
    m.status = status;
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(m.detail, sizeof m.detail, fmt, ap);
    va_end(ap);
    return mach_msg(&m.head, MACH_SEND_MSG | MACH_SEND_TIMEOUT, sizeof m, 0, MACH_PORT_NULL, 5000, MACH_PORT_NULL);
}

static int recv_msg(mach_port_t port, recv_buf_t *buf, int timeout_ms) {
    memset(buf, 0, sizeof *buf);
    return mach_msg(&buf->head, MACH_RCV_MSG | MACH_RCV_TIMEOUT, 0, sizeof *buf, port, (mach_msg_timeout_t)timeout_ms,
                    MACH_PORT_NULL);
}

// ---------------------------------------------------------------- transport (the only place that differs)

// Parent: make `port` (a send right) reachable by the child that is about to be spawned.
// Returns 0 or a kern_return_t. `undo` restores whatever was changed once the child has been spawned.
static int transport_publish(const struct opts *o, mach_port_t port, mach_port_t *saved) {
    switch (o->transport) {
    case T_SPECIAL:
        // The child inherits the parent's bootstrap special port through posix_spawn and exec.
        *saved = MACH_PORT_NULL;
        if (task_get_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, saved) != KERN_SUCCESS) return -1;
        return task_set_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, port);
    case T_REGISTERED: {
        mach_port_t arr[1] = {port};
        return mach_ports_register(mach_task_self(), arr, 1);
    }
    case T_BOOTSTRAP:
        return bootstrap_register(bootstrap_port, (char *)o->boot_name, port);
    }
    return -1;
}

static void transport_unpublish(const struct opts *o, mach_port_t saved) {
    if (o->transport == T_SPECIAL && saved != MACH_PORT_NULL)
        task_set_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, saved);
}

// Child: obtain the port the parent published.
static int transport_fetch(const struct opts *o, mach_port_t *port) {
    switch (o->transport) {
    case T_SPECIAL:
        return task_get_special_port(mach_task_self(), TASK_BOOTSTRAP_PORT, port);
    case T_REGISTERED: {
        mach_port_array_t arr = NULL;
        mach_msg_type_number_t n = 0;
        kern_return_t kr = mach_ports_lookup(mach_task_self(), &arr, &n);
        if (kr != KERN_SUCCESS) return kr;
        if (n < 1 || arr[0] == MACH_PORT_NULL) return -2;
        *port = arr[0];
        return 0;
    }
    case T_BOOTSTRAP:
        return bootstrap_look_up(bootstrap_port, (char *)o->boot_name, port);
    }
    return -1;
}

// ---------------------------------------------------------------- shared helpers

static kern_return_t map_entry(mach_port_t entry, vm_prot_t cur, vm_prot_t max, mach_vm_address_t *addr) {
    *addr = 0;
    return mach_vm_map(mach_task_self(), addr, g_size, 0, VM_FLAGS_ANYWHERE, entry, 0, FALSE, cur, max,
                       VM_INHERIT_NONE);
}

static int has(const void *base, size_t off, const char *pat) { return memcmp((const char *)base + off, pat, PAT_LEN) == 0; }
static void put(void *base, size_t off, const char *pat) { memcpy((char *)base + off, pat, PAT_LEN); }

static const char *op_name(uint32_t op) { return op == OP_READONLY ? "readonly" : "map-rw"; }

// ---------------------------------------------------------------- child

static int child_main(const struct opts *o) {
    alarm(60);
    mach_port_t parent_port = MACH_PORT_NULL, mine = MACH_PORT_NULL;
    int kr = transport_fetch(o, &parent_port);
    if (kr != 0 || parent_port == MACH_PORT_NULL) {
        fprintf(stderr, "child: transport_fetch kr=0x%x\n", kr);
        return 2;
    }
    if ((kr = mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &mine)) != 0) return 3;
    if ((kr = send_port(parent_port, mine, MACH_MSG_TYPE_MAKE_SEND, 0, 0, sizeof(hello_msg_t), o->timeout_ms, 0)) != 0) {
        fprintf(stderr, "child: hello send kr=0x%x\n", kr);
        return 4;
    }
    recv_buf_t buf;
    if ((kr = recv_msg(mine, &buf, o->timeout_ms)) != 0) {
        fprintf(stderr, "child: command receive kr=0x%x\n", kr);
        return 5;
    }
    mach_port_t entry = buf.cmd.port.name;
    uint32_t op = buf.cmd.op;
    mach_vm_address_t addr;
    if (op == OP_READONLY) {
        kern_return_t rw = map_entry(entry, RW, RW, &addr);
        if (rw == KERN_SUCCESS) {
            send_reply(parent_port, 1, 1, "writable map of a read-only entry succeeded");
            return 0;
        }
        kern_return_t ro = map_entry(entry, VM_PROT_READ, VM_PROT_READ, &addr);
        if (ro != KERN_SUCCESS)
            send_reply(parent_port, 1, 1, "read-only map failed kr=0x%x (writable map kr=0x%x)", ro, rw);
        else if (!has((void *)addr, g_off_a, PAT_A))
            send_reply(parent_port, 1, 1, "read-only map does not show A (writable map kr=0x%x)", rw);
        else
            send_reply(parent_port, 1, 0, "writable map kr=0x%x read-only map shows A", rw);
        return 0;
    }
    if ((kr = map_entry(entry, RW, RW, &addr)) != KERN_SUCCESS) {
        send_reply(parent_port, 1, 1, "child mach_vm_map kr=0x%x", kr);
        return 0;
    }
    if (!has((void *)addr, g_off_a, PAT_A)) {
        send_reply(parent_port, 1, 1, "child does not see A at +0x%zx", g_off_a);
        return 0;
    }
    put((void *)addr, g_off_b, PAT_B);
    send_reply(parent_port, 1, 0, "child saw A and wrote B at +0x%zx", g_off_b);
    if (o->hold_ms > 0) {
        int seen = 0;
        for (int waited = 0; waited <= o->hold_ms && !seen; waited += 20) {
            seen = has((void *)addr, g_off_c, PAT_C);
            if (!seen) usleep(20 * 1000);
        }
        send_reply(parent_port, 2, seen ? 0 : 1, seen ? "child saw C at +0x%zx" : "child did not see C at +0x%zx within %d ms",
                   g_off_c, o->hold_ms);
    }
    (void)op_name;
    return 0;
}

// ---------------------------------------------------------------- parent

struct session {
    pid_t pid;
    mach_port_t inbox, child_port;
};

static void session_end(struct session *s) {
    if (s->pid > 0) {
        kill(s->pid, SIGKILL);
        int st;
        waitpid(s->pid, &st, 0);
        s->pid = 0;
    }
    if (s->inbox != MACH_PORT_NULL) mach_port_mod_refs(mach_task_self(), s->inbox, MACH_PORT_RIGHT_RECEIVE, -1);
    s->inbox = MACH_PORT_NULL;
}

// Spawns the child and completes the hello. Returns 0, or -1 with `err` set.
static int session_begin(const struct opts *o, const char *casename, struct session *s, char *err, size_t errn) {
    memset(s, 0, sizeof *s);
    mach_port_t send_right;
    kern_return_t kr = mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &s->inbox);
    if (kr == KERN_SUCCESS) kr = mach_port_insert_right(mach_task_self(), s->inbox, s->inbox, MACH_MSG_TYPE_MAKE_SEND);
    if (kr != KERN_SUCCESS) {
        snprintf(err, errn, "port setup kr=0x%x", kr);
        return -1;
    }
    send_right = s->inbox;
    mach_port_t saved = MACH_PORT_NULL;
    int tr = transport_publish(o, send_right, &saved);
    if (tr != 0) {
        snprintf(err, errn, "transport publish kr=0x%x", tr);
        session_end(s);
        return -1;
    }
    char hold[16], tmo[16], tname[16];
    snprintf(hold, sizeof hold, "%d", o->hold_ms);
    snprintf(tmo, sizeof tmo, "%d", o->timeout_ms);
    snprintf(tname, sizeof tname, "%s", o->transport == T_SPECIAL ? "special" : o->transport == T_REGISTERED ? "registered" : "bootstrap");
    char *argv[16];
    int n = 0;
    argv[n++] = (char *)o->self;
    argv[n++] = "--child";
    argv[n++] = "--case";
    argv[n++] = (char *)casename;
    argv[n++] = "--hold-ms";
    argv[n++] = hold;
    argv[n++] = "--timeout-ms";
    argv[n++] = tmo;
    argv[n++] = "--transport";
    argv[n++] = tname;
    if (o->boot_name) {
        argv[n++] = "--boot-name";
        argv[n++] = (char *)o->boot_name;
    }
    argv[n] = NULL;
    int rc = posix_spawn(&s->pid, o->self, NULL, NULL, argv, environ);
    transport_unpublish(o, saved);
    if (rc != 0) {
        snprintf(err, errn, "posix_spawn errno=%d", rc);
        s->pid = 0;
        session_end(s);
        return -1;
    }
    recv_buf_t buf;
    // With the special-port transport the inbox is also the child's bootstrap port, so libSystem's own
    // bootstrap traffic arrives here too; drop everything that is not our hello.
    int stray = 0;
    for (;;) {
        kr = recv_msg(s->inbox, &buf, o->timeout_ms);
        if (kr != KERN_SUCCESS) {
            snprintf(err, errn, "no hello from child kr=0x%x (%d stray messages)", kr, stray);
            session_end(s);
            return -1;
        }
        if (buf.head.msgh_id == HELLO_ID) break;
        mach_msg_destroy(&buf.head);
        if (++stray > 64) {
            snprintf(err, errn, "no hello from child, %d stray messages", stray);
            session_end(s);
            return -1;
        }
    }
    s->child_port = buf.hello.port.name;
    return 0;
}

static int session_command(const struct opts *o, struct session *s, mach_port_t entry, uint32_t op, char *err, size_t errn) {
    kern_return_t kr = send_port(s->child_port, entry, MACH_MSG_TYPE_COPY_SEND, op, g_size, sizeof(cmd_msg_t), o->timeout_ms, 1);
    if (kr != KERN_SUCCESS) {
        int st = 0;
        pid_t w = waitpid(s->pid, &st, WNOHANG);
        snprintf(err, errn, "send entry to child kr=0x%x (child %s, status 0x%x)", kr, w == s->pid ? "exited" : "running", st);
        if (w == s->pid) s->pid = 0;
        return -1;
    }
    return 0;
}

static int session_reply(const struct opts *o, struct session *s, int timeout_ms, reply_msg_t *out, char *err, size_t errn) {
    recv_buf_t buf;
    // With the special-port transport the inbox is also the child's bootstrap port, so libSystem's own traffic arrives
    // here too: only a message with the reply id and the reply's size is the child's reply, and every other one is
    // destroyed (releasing what it carries) and counted, never read as a reply.
    int stray = 0;
    for (;;) {
        kern_return_t kr = recv_msg(s->inbox, &buf, timeout_ms);
        if (kr != KERN_SUCCESS) {
            snprintf(err, errn, "no reply from child kr=0x%x (%d stray messages)", kr, stray);
            return -1;
        }
        if (buf.head.msgh_id == REPLY_ID && buf.head.msgh_size == sizeof(reply_msg_t)) break;
        mach_msg_destroy(&buf.head);
        if (++stray > 64) {
            snprintf(err, errn, "no reply from child, %d stray messages", stray);
            return -1;
        }
    }
    *out = buf.reply;
    out->detail[sizeof out->detail - 1] = 0;
    (void)o;
    return 0;
}

static int g_pass, g_fail;

static void report(const char *name, int ok, const char *fmt, ...) {
    char d[400];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(d, sizeof d, fmt, ap);
    va_end(ap);
    printf("CASE %s %s %s\n", name, ok ? "PASS" : "FAIL", d);
    fflush(stdout);
    if (ok) g_pass++; else g_fail++;
}

// Shared by anon-create and anon-region: memory is `base`, entry is `entry`, A was written through `base`.
static void exchange_and_check(const struct opts *o, const char *name, mach_port_t entry, void *base) {
    struct session s;
    char err[160];
    reply_msg_t r;
    if (session_begin(o, name, &s, err, sizeof err) != 0) { report(name, 0, "%s", err); return; }
    if (session_command(o, &s, entry, OP_MAP_RW, err, sizeof err) != 0 ||
        session_reply(o, &s, o->timeout_ms, &r, err, sizeof err) != 0) {
        session_end(&s);
        report(name, 0, "%s", err);
        return;
    }
    session_end(&s);
    if (r.status != 0) { report(name, 0, "%s", r.detail); return; }
    if (!has(base, g_off_b, PAT_B)) { report(name, 0, "parent does not see B at +0x%zx after child wrote it (%s)", g_off_b, r.detail); return; }
    report(name, 1, "%s; parent saw B", r.detail);
}

static void case_anon_create(const struct opts *o) {
    const char *name = "anon-create";
    mach_vm_size_t size = g_size;
    mach_port_t entry = MACH_PORT_NULL;
    kern_return_t kr = mach_make_memory_entry_64(mach_task_self(), &size, 0, MAP_MEM_NAMED_CREATE | RW, &entry, MACH_PORT_NULL);
    if (kr != KERN_SUCCESS) { report(name, 0, "mach_make_memory_entry_64 kr=0x%x", kr); return; }
    mach_vm_address_t addr;
    if ((kr = map_entry(entry, RW, RW, &addr)) != KERN_SUCCESS) { report(name, 0, "parent mach_vm_map kr=0x%x", kr); return; }
    put((void *)addr, g_off_a, PAT_A);
    exchange_and_check(o, name, entry, (void *)addr);
    mach_vm_deallocate(mach_task_self(), addr, g_size);
    mach_port_deallocate(mach_task_self(), entry);
}

static void case_anon_region(const struct opts *o) {
    const char *name = "anon-region";
    mach_vm_address_t region = 0;
    kern_return_t kr = mach_vm_allocate(mach_task_self(), &region, g_size, VM_FLAGS_ANYWHERE);
    if (kr != KERN_SUCCESS) { report(name, 0, "mach_vm_allocate kr=0x%x", kr); return; }
    mach_vm_size_t size = g_size;
    mach_port_t entry = MACH_PORT_NULL;
    kr = mach_make_memory_entry_64(mach_task_self(), &size, region, MAP_MEM_VM_SHARE | RW, &entry, MACH_PORT_NULL);
    if (kr != KERN_SUCCESS) { report(name, 0, "mach_make_memory_entry_64 kr=0x%x", kr); return; }
    put((void *)region, g_off_a, PAT_A);  // written after the entry exists, through the original addresses
    exchange_and_check(o, name, entry, (void *)region);
    mach_vm_deallocate(mach_task_self(), region, g_size);
    mach_port_deallocate(mach_task_self(), entry);
}

// file-region and file-late-write.
static void case_file(const struct opts *o, int late) {
    const char *name = late ? "file-late-write" : "file-region";
    if (!o->file) { report(name, 0, "needs --file PATH"); return; }
    int fd = open(o->file, O_RDWR | O_CREAT | O_TRUNC, 0666);
    if (fd < 0) { report(name, 0, "open %s errno=%d", o->file, errno); return; }
    if (ftruncate(fd, (off_t)g_size) != 0) { report(name, 0, "ftruncate errno=%d", errno); close(fd); return; }
    void *map = mmap(NULL, g_size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    if (map == MAP_FAILED) { report(name, 0, "mmap MAP_SHARED errno=%d", errno); close(fd); return; }
    put(map, g_off_a, PAT_A);
    mach_vm_size_t size = g_size;
    mach_port_t entry = MACH_PORT_NULL;
    kern_return_t kr = mach_make_memory_entry_64(mach_task_self(), &size, (memory_object_offset_t)(uintptr_t)map,
                                                 MAP_MEM_VM_SHARE | RW, &entry, MACH_PORT_NULL);
    if (kr != KERN_SUCCESS) { report(name, 0, "mach_make_memory_entry_64 over file mapping kr=0x%x", kr); goto out; }
    printf("INFO file path=%s size=%zu A@%zu=%s B@%zu=%s C@%zu=%s\n", o->file, g_size, g_off_a, PAT_A, g_off_b, PAT_B, g_off_c, PAT_C);
    fflush(stdout);
    struct session s;
    char err[160];
    reply_msg_t r;
    if (session_begin(o, name, &s, err, sizeof err) != 0) { report(name, 0, "%s", err); goto out; }
    if (session_command(o, &s, entry, OP_MAP_RW, err, sizeof err) != 0 ||
        session_reply(o, &s, o->timeout_ms, &r, err, sizeof err) != 0) {
        session_end(&s);
        report(name, 0, "%s", err);
        goto out;
    }
    if (r.status != 0) { session_end(&s); report(name, 0, "%s", r.detail); goto out; }
    char buf[PAT_LEN];
    int via_map = has(map, g_off_b, PAT_B);
    int via_file = pread(fd, buf, PAT_LEN, (off_t)g_off_b) == (ssize_t)PAT_LEN && memcmp(buf, PAT_B, PAT_LEN) == 0;
    int ms = msync(map, g_size, MS_SYNC);
    if (!late) {
        session_end(&s);
        report(name, via_map && via_file && ms == 0, "%s; parent mmap sees B=%d, pread of file sees B=%d, msync=%d", r.detail, via_map, via_file, ms);
        goto out;
    }
    printf("INFO file-late-write holding ms=%d\n", o->hold_ms);
    fflush(stdout);
    reply_msg_t r2;
    int got = session_reply(o, &s, o->hold_ms + o->timeout_ms, &r2, err, sizeof err);
    session_end(&s);
    if (got != 0) { report(name, 0, "%s", err); goto out; }
    int c_map = has(map, g_off_c, PAT_C);
    int c_file = pread(fd, buf, PAT_LEN, (off_t)g_off_c) == (ssize_t)PAT_LEN && memcmp(buf, PAT_C, PAT_LEN) == 0;
    report(name, via_map && via_file && r2.status == 0, "%s; B via mmap=%d via pread=%d; parent sees C: mmap=%d pread=%d", r2.detail, via_map, via_file, c_map, c_file);
out:
    if (entry != MACH_PORT_NULL) mach_port_deallocate(mach_task_self(), entry);
    munmap(map, g_size);
    close(fd);
}

static void case_readonly(const struct opts *o) {
    const char *name = "readonly";
    mach_vm_address_t region = 0;
    kern_return_t kr = mach_vm_allocate(mach_task_self(), &region, g_size, VM_FLAGS_ANYWHERE);
    if (kr != KERN_SUCCESS) { report(name, 0, "mach_vm_allocate kr=0x%x", kr); return; }
    put((void *)region, g_off_a, PAT_A);
    mach_vm_size_t size = g_size;
    mach_port_t entry = MACH_PORT_NULL;
    kr = mach_make_memory_entry_64(mach_task_self(), &size, region, MAP_MEM_VM_SHARE | VM_PROT_READ, &entry, MACH_PORT_NULL);
    if (kr != KERN_SUCCESS) { report(name, 0, "mach_make_memory_entry_64 read-only kr=0x%x", kr); return; }
    struct session s;
    char err[160];
    reply_msg_t r;
    if (session_begin(o, name, &s, err, sizeof err) != 0) { report(name, 0, "%s", err); return; }
    if (session_command(o, &s, entry, OP_READONLY, err, sizeof err) != 0 ||
        session_reply(o, &s, o->timeout_ms, &r, err, sizeof err) != 0) {
        session_end(&s);
        report(name, 0, "%s", err);
        return;
    }
    session_end(&s);
    report(name, r.status == 0, "%s", r.detail);
    mach_vm_deallocate(mach_task_self(), region, g_size);
    mach_port_deallocate(mach_task_self(), entry);
}

static int want(const struct opts *o, const char *name) { return !o->only || strcmp(o->only, name) == 0; }

static int parse_int(const char *s) { return atoi(s); }

int main(int argc, char **argv) {
    struct opts o = {.timeout_ms = 10000, .transport = T_SPECIAL};
    int child = 0;
    for (int i = 1; i < argc; i++) {
        const char *a = argv[i];
        int more = i + 1 < argc;
        if (!strcmp(a, "--child")) child = 1;
        else if (!strcmp(a, "--case") && more) o.only = argv[++i];
        else if (!strcmp(a, "--file") && more) o.file = argv[++i];
        else if (!strcmp(a, "--hold-ms") && more) o.hold_ms = parse_int(argv[++i]);
        else if (!strcmp(a, "--timeout-ms") && more) o.timeout_ms = parse_int(argv[++i]);
        else if (!strcmp(a, "--boot-name") && more) o.boot_name = argv[++i];
        else if (!strcmp(a, "--child-exe") && more) o.self = argv[++i];  // for testing the timeout path
        else if (!strcmp(a, "--transport") && more) {
            const char *t = argv[++i];
            if (!strcmp(t, "special")) o.transport = T_SPECIAL;
            else if (!strcmp(t, "registered")) o.transport = T_REGISTERED;
            else if (!strcmp(t, "bootstrap")) o.transport = T_BOOTSTRAP;
            else { fprintf(stderr, "unknown transport %s\n", t); return 64; }
        } else {
            fprintf(stderr, "usage: %s [--case NAME] [--file PATH] [--hold-ms N] [--timeout-ms N] [--transport special|registered|bootstrap]\n", argv[0]);
            return 64;
        }
    }
    g_pg = (size_t)vm_page_size;
    g_size = PAGES * g_pg;
    g_off_a = 0;
    g_off_b = g_pg + 64;
    g_off_c = 2 * g_pg + 128;
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (child) return child_main(&o);

    char path[4096];
    uint32_t n = sizeof path;
    char real[4096];
    if (o.self) {}
    else if (_NSGetExecutablePath(path, &n) == 0 && realpath(path, real)) o.self = strdup(real);
    else o.self = argv[0];
    char name[96];
    snprintf(name, sizeof name, "org.sugarplum.memory-entry-probe.%d", getpid());
    if (!o.boot_name) o.boot_name = strdup(name);
    signal(SIGPIPE, SIG_IGN);

    if (want(&o, "anon-create")) case_anon_create(&o);
    if (want(&o, "anon-region")) case_anon_region(&o);
    if (want(&o, "file-region")) case_file(&o, 0);
    if (want(&o, "file-late-write")) {
        if (o.hold_ms <= 0) { printf("CASE file-late-write SKIP --hold-ms is 0\n"); fflush(stdout); }
        else case_file(&o, 1);
    }
    if (want(&o, "readonly")) case_readonly(&o);
    printf("RESULT pass=%d fail=%d\n", g_pass, g_fail);
    return g_fail == 0 ? 0 : 1;
}
