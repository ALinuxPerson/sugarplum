// Experiment shim inserted into Apple's launchservicesd by aqua-vm-apple-lsd.sh.
// darlingserver stamps every audit token with audit session 0, while
// getaudit_addr in the same prefix reports session 100000. The daemon takes a
// session id from each place and aborts when they disagree. It also sends the
// daemon's asynchronous replies, which Darling drops, and traces requests.
#include <bsm/libbsm.h>
#include <stdio.h>
#include <stdlib.h>
#include <xpc/xpc.h>

// Apple's daemon logs its replies but not its requests, so log both, and note
// when the handler returns: a request with no reply shows up as a gap.
static void a4d_log(const char *what, const void *connection, xpc_object_t message) {
    char *text = message ? xpc_copy_description(message) : NULL;
    fprintf(stderr, "[lsd-trace] %s conn=%p %s\n", what, connection, text ? text : "");
    free(text);
}

static void a4d_set_event_handler(xpc_connection_t connection, xpc_handler_t handler) {
    xpc_connection_set_event_handler(connection, ^(xpc_object_t event) {
        a4d_log("rx", connection, event);
        handler(event);
        a4d_log("handled", connection, NULL);
    });
}

static void a4d_send_message(xpc_connection_t connection, xpc_object_t message) {
    a4d_log("tx", connection, message);
    xpc_connection_send_message(connection, message);
}

static au_asid_t a4d_audit_token_to_asid(audit_token_t token) {
    au_asid_t asid = audit_token_to_asid(token);
    return asid == 0 ? 100000 : asid;
}

// Darling's xpc_dictionary_send_reply has an empty body, so replies sent with it
// never reach the client. Send them the way the daemon's other path does.
extern void xpc_dictionary_send_reply(xpc_object_t reply);
static void a4d_send_reply(xpc_object_t reply) {
    xpc_connection_t connection = xpc_dictionary_get_remote_connection(reply);
    a4d_log("send_reply", connection, reply);
    if (connection) {
        xpc_connection_send_message(connection, reply);
    }
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } interpose[] = {
    {(const void *)a4d_set_event_handler, (const void *)xpc_connection_set_event_handler},
    {(const void *)a4d_send_reply, (const void *)xpc_dictionary_send_reply},
    {(const void *)a4d_send_message, (const void *)xpc_connection_send_message},
    {(const void *)a4d_audit_token_to_asid, (const void *)audit_token_to_asid},
};
