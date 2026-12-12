/* Finder-only additions to the libSystem eligibility re-export. */
#include <xpc/xpc.h>

xpc_object_t xpc_array_create_empty(void) {
    return xpc_array_create(NULL, 0);
}
