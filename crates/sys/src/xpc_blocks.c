#include <dispatch/dispatch.h>
#include <xpc/xpc.h>

/* Translate Apple block callbacks into synchronous C function calls. */
typedef void (*a4d_event_callback)(void *, xpc_object_t, xpc_object_t);
typedef bool (*a4d_dictionary_callback)(void *, const char *, xpc_object_t);

void a4d_xpc_handle(xpc_connection_t connection, a4d_event_callback callback, void *context) {
    xpc_connection_set_event_handler(connection, ^(xpc_object_t event) {
        callback(context, connection, event);
    });
}

void a4d_xpc_apply(xpc_object_t dictionary, a4d_dictionary_callback callback, void *context) {
    xpc_dictionary_apply(dictionary, ^bool(const char *key, xpc_object_t value) {
        return callback(context, key, value);
    });
}

int a4d_xpc_kind(xpc_object_t object) {
    xpc_type_t type = xpc_get_type(object);
    if (type == XPC_TYPE_DICTIONARY) return 1;
    if (type == XPC_TYPE_CONNECTION) return 2;
    if (type == XPC_TYPE_ENDPOINT) return 3;
    if (object == XPC_ERROR_CONNECTION_INVALID) return 4;
    if (type == XPC_TYPE_ERROR) return 5;
    return 0;
}

void a4d_xpc_send_reply(xpc_connection_t connection, xpc_object_t request, dispatch_queue_t queue,
                        a4d_event_callback callback) {
    xpc_connection_send_message_with_reply(connection, request, queue, ^(xpc_object_t reply) {
        callback(NULL, connection, reply);
    });
}
