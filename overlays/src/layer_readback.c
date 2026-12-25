// The interpose table of libsugarplum-layer-readback.dylib (crates/layer-readback). Inserted with DYLD_INSERT_LIBRARIES
// into an app that runs on Apple's SkyLight, it replaces exactly the symbols listed in
// crates/layer-readback/interposed.txt, and nothing else. Two of the replacements are Rust (the readback itself). The others
// are here: each calls Apple's function, returns what it returned, and tells the readback about it if it succeeded.
#include <CoreGraphics/CoreGraphics.h>
#include <stdint.h>

extern int sugarplum_layer_readback_create(uint32_t cid, uint32_t *context_id, uint32_t *port);
extern int sugarplum_layer_readback_set_window(uint32_t cid, uint32_t wid, void *context);
extern void sugarplum_layer_readback_surface_added(uint32_t cid, uint32_t wid, uint32_t sid);
extern void sugarplum_layer_readback_surface_removed(uint32_t wid, uint32_t sid);
extern void sugarplum_layer_readback_surface_moved(uint32_t wid, uint32_t sid, CGRect bounds);
extern void sugarplum_layer_readback_surface_bound(uint32_t wid, uint32_t sid, int kind, uint32_t id);
extern void sugarplum_layer_readback_surface_ordered(uint32_t wid, uint32_t sid, int place, uint32_t relative);
extern void sugarplum_layer_readback_event_taken(void);

// The functions being replaced; they resolve to Apple's SkyLight at run time. They are weak imports, so that a
// process that inherits DYLD_INSERT_LIBRARIES without ever loading SkyLight (a shell, a helper tool) still loads this
// library: these symbols are then null, and so is the replacee of each interpose tuple. The build checks that all are
// weak (`nm -m -u` says "weak external"). That such a tuple is inert (a null pointer in another image stays null) was
// observed on macOS's own dyld only; under Darling's dyld it is still to be checked.
extern int SLSCreateLayerContext(uint32_t cid, uint32_t *context_id, uint32_t *port) __attribute__((weak_import));
extern int SLSSetWindowLayerContext(uint32_t cid, uint32_t wid, void *context) __attribute__((weak_import));
extern int SLSAddSurface(uint32_t cid, uint32_t wid, uint32_t *sid) __attribute__((weak_import));
extern int SLSRemoveSurface(uint32_t cid, uint32_t wid, uint32_t sid) __attribute__((weak_import));
extern int SLSSetSurfaceBounds(uint32_t cid, uint32_t wid, uint32_t sid, CGRect bounds) __attribute__((weak_import));
extern int SLSBindSurface(uint32_t cid, uint32_t wid, uint32_t sid, int kind, int flags, uint32_t id)
    __attribute__((weak_import));
extern int SLSOrderSurface(uint32_t cid, uint32_t wid, uint32_t sid, int place, uint32_t relative)
    __attribute__((weak_import));
extern CGEventRef SLEventCreateNextEvent(uint32_t cid) __attribute__((weak_import));

// dyld does not apply an interpose table to the image that has it, so each of these calls reaches Apple's function.

static int add_surface(uint32_t cid, uint32_t wid, uint32_t *sid) {
    int status = SLSAddSurface(cid, wid, sid);
    if (status == 0 && sid) sugarplum_layer_readback_surface_added(cid, wid, *sid);
    return status;
}

static int remove_surface(uint32_t cid, uint32_t wid, uint32_t sid) {
    int status = SLSRemoveSurface(cid, wid, sid);
    if (status == 0) sugarplum_layer_readback_surface_removed(wid, sid);
    return status;
}

static int set_surface_bounds(uint32_t cid, uint32_t wid, uint32_t sid, CGRect bounds) {
    int status = SLSSetSurfaceBounds(cid, wid, sid, bounds);
    if (status == 0) sugarplum_layer_readback_surface_moved(wid, sid, bounds);
    return status;
}

static int bind_surface(uint32_t cid, uint32_t wid, uint32_t sid, int kind, int flags, uint32_t id) {
    int status = SLSBindSurface(cid, wid, sid, kind, flags, id);
    if (status == 0) sugarplum_layer_readback_surface_bound(wid, sid, kind, id);
    return status;
}

static int order_surface(uint32_t cid, uint32_t wid, uint32_t sid, int place, uint32_t relative) {
    int status = SLSOrderSurface(cid, wid, sid, place, relative);
    if (status == 0) sugarplum_layer_readback_surface_ordered(wid, sid, place, relative);
    return status;
}

static CGEventRef create_next_event(uint32_t cid) {
    CGEventRef event = SLEventCreateNextEvent(cid);
    if (event) sugarplum_layer_readback_event_taken();
    return event;
}

#define SUGARPLUM_INTERPOSE(replacement, replacee)                                                          \
    __attribute__((used)) static const struct { const void *replacement; const void *replacee; }           \
        interpose_##replacee __attribute__((section("__DATA,__interpose"))) = {                              \
            (const void *)(uintptr_t)&replacement, (const void *)(uintptr_t)&replacee}

SUGARPLUM_INTERPOSE(sugarplum_layer_readback_create, SLSCreateLayerContext);
SUGARPLUM_INTERPOSE(sugarplum_layer_readback_set_window, SLSSetWindowLayerContext);
SUGARPLUM_INTERPOSE(add_surface, SLSAddSurface);
SUGARPLUM_INTERPOSE(remove_surface, SLSRemoveSurface);
SUGARPLUM_INTERPOSE(set_surface_bounds, SLSSetSurfaceBounds);
SUGARPLUM_INTERPOSE(bind_surface, SLSBindSurface);
SUGARPLUM_INTERPOSE(order_surface, SLSOrderSurface);
SUGARPLUM_INTERPOSE(create_next_event, SLEventCreateNextEvent);
