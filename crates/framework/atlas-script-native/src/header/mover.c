/* scripts/mover.c: moves each entity along x by its speed, twice as fast while `run` is held. */
#include "atlas.h"

static AtlasEngine engine;

static int32_t tick(AtlasBatch *batch, AtlasFailure *failure)
{
    /* The columns, in the order of the leaves below. */
    double *x = (double *)batch->columns[0];
    const double *speed = (const double *)batch->columns[1];

    for (batch->row = batch->first; batch->row < batch->count; batch->row++) {
        uint32_t row = batch->row;
        uint8_t run = 0;
        int32_t status = atlas_input_down(&engine, batch, atlas_str("run"), &run);
        if (status != ATLAS_OK) return status;
        if (speed[row] < 0.0) return atlas_fail(failure, "a speed is not below 0", __LINE__);
        x[row] += speed[row] * (run ? 2.0 : 1.0) * batch->dt;
    }
    return ATLAS_OK;
}

ATLAS_EXPORT int32_t atlas_native_module_entry(const AtlasHostApi *api, AtlasNativeModuleInfo *out)
{
    static AtlasLeaf place[1], own[1];
    static AtlasComponent components[2];
    static AtlasScript mover;
    static const AtlasScript *scripts[1];

    /* An engine this header is not of may have less room: look before writing the rest. */
    out->abi_major = ATLAS_ABI_MAJOR;
    out->api_level = ATLAS_API_LEVEL;
    if (out->size < sizeof(AtlasNativeModuleInfo)) return ATLAS_ERR_VERSION;
    if (atlas_engine_find(&engine, api) != ATLAS_OK) return ATLAS_ERR_VERSION;

    /* Read and written back. */
    place[0].path = atlas_str("translation.x");
    place[0].type = ATLAS_LEAF_F64;
    place[0].write = 1;
    components[0].name = atlas_str("LocalTransform");
    components[0].leaves = place;
    components[0].leaves_len = 1;
    components[0].write = 1;
    /* Only read. */
    own[0].path = atlas_str("speed");
    own[0].type = ATLAS_LEAF_F64;
    components[1].name = atlas_str("Mover");
    components[1].leaves = own;
    components[1].leaves_len = 1;

    mover.size = sizeof(AtlasScript);
    mover.file = atlas_str("scripts/mover.c");
    mover.components = components;
    mover.components_len = 2;
    mover.tick = tick;
    scripts[0] = &mover;

    out->size = sizeof(AtlasNativeModuleInfo);
    out->scripts_len = 1;
    out->scripts = scripts;
    return ATLAS_OK;
}
