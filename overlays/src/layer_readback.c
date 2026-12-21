// The interpose table of libsugarplum-layer-readback.dylib (crates/layer-readback). Inserted with DYLD_INSERT_LIBRARIES
// into an app that runs on Apple's SkyLight, it replaces exactly the symbols listed in
// crates/layer-readback/interposed.txt, and nothing else. The replacements are Rust (the readback itself).
#include <stdint.h>

extern int sugarplum_layer_readback_create(uint32_t cid, uint32_t *context_id, uint32_t *port);
extern int sugarplum_layer_readback_set_window(uint32_t cid, uint32_t wid, void *context);

// The two functions being replaced; they resolve to Apple's SkyLight at run time.
extern int SLSCreateLayerContext(uint32_t cid, uint32_t *context_id, uint32_t *port);
extern int SLSSetWindowLayerContext(uint32_t cid, uint32_t wid, void *context);

#define SUGARPLUM_INTERPOSE(replacement, replacee)                                                          \
    __attribute__((used)) static const struct { const void *replacement; const void *replacee; }           \
        interpose_##replacee __attribute__((section("__DATA,__interpose"))) = {                              \
            (const void *)(uintptr_t)&replacement, (const void *)(uintptr_t)&replacee}

SUGARPLUM_INTERPOSE(sugarplum_layer_readback_create, SLSCreateLayerContext);
SUGARPLUM_INTERPOSE(sugarplum_layer_readback_set_window, SLSSetWindowLayerContext);
