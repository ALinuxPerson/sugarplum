// Read the live Big Sur LaunchServices session without registering an app.
// The VM runner bounds this synchronous query with timeout. The command
// numbers, types and session match the isolated daemon's XPC trace.
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <xpc/xpc.h>

static xpc_object_t query(xpc_connection_t server, int64_t command, uint64_t asn) {
    xpc_object_t request = xpc_dictionary_create(NULL, NULL, 0);
    xpc_dictionary_set_int64(request, "command", command);
    xpc_dictionary_set_int64(request, "session", 100000);
    if (command == 100) {
        xpc_dictionary_set_uint64(request, "clientversion", 277872640);
    } else if (command == 310) {
        // Big Sur _LSCopyApplicationArray at 0x7fff2087704f uses 310.
        // 320 is the front-to-back list and can omit UI elements like Dock.
        xpc_dictionary_set_bool(request, "includeNonRunningApplications", false);
    } else if (command == 360) {
        xpc_dictionary_set_uint64(request, "asn", asn);
        xpc_object_t keys = xpc_array_create(NULL, 0);
        xpc_array_set_string(keys, XPC_ARRAY_APPEND, "pid");
        xpc_array_set_string(keys, XPC_ARRAY_APPEND, "CFBundleIdentifier");
        xpc_dictionary_set_value(request, "restrictto", keys);
        xpc_release(keys);
    }
    xpc_object_t reply = xpc_connection_send_message_with_reply_sync(server, request);
    xpc_release(request);
    if (!reply || xpc_get_type(reply) != XPC_TYPE_DICTIONARY ||
        !xpc_dictionary_get_bool(reply, "success")) {
        fprintf(stderr, "LaunchServices command %" PRId64 " failed\n", command);
        exit(1);
    }
    return reply;
}

int main(int argc, char **argv) {
    if (argc > 2 || (argc == 2 && strcmp(argv[1], "front") != 0)) return 2;
    xpc_connection_t server = xpc_connection_create_mach_service(
        "com.apple.coreservices.launchservicesd", NULL, 0);
    if (!server) return 1;
    xpc_connection_set_event_handler(server, ^(xpc_object_t event) { (void)event; });
    xpc_connection_resume(server);
    xpc_object_t setup = query(server, 100, 0);
    if (xpc_dictionary_get_uint64(setup, "serverversion") != 277872640) return 1;
    xpc_release(setup);

    xpc_object_t listing = query(server, 310, 0);
    xpc_object_t apps = xpc_dictionary_get_value(listing, "result");
    if (!apps || xpc_get_type(apps) != XPC_TYPE_ARRAY) return 1;
    for (size_t i = 0; i < xpc_array_get_count(apps); ++i) {
        uint64_t asn = xpc_array_get_uint64(apps, i);
        if (!asn) return 1;
        xpc_object_t reply = query(server, 360, asn);
        xpc_object_t info = xpc_dictionary_get_value(reply, "result");
        if (!info || xpc_get_type(info) != XPC_TYPE_DICTIONARY) return 1;
        const char *bundle = xpc_dictionary_get_string(info, "CFBundleIdentifier");
        int64_t pid = xpc_dictionary_get_int64(info, "pid");
        if (!bundle || pid <= 0) return 1;
        printf("APP %s %" PRId64 " %" PRIu64 "\n", bundle, pid, asn);
        xpc_release(reply);
    }
    xpc_release(listing);
    if (argc == 2) {
        xpc_object_t front = query(server, 300, 0);
        printf("FRONT %" PRIu64 "\n", xpc_dictionary_get_uint64(front, "asn"));
        xpc_release(front);
    }
    xpc_connection_cancel(server);
    xpc_release(server);
    return 0;
}
