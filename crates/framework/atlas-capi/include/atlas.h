/*
 * atlas.h: the C interface of the Atlas Engine for the scripts of a game.
 *
 * Made from the table of engine calls by `atlas-ci regen`: do not edit it.
 *
 * A module is a library with the scripts of a game, in C or in any language that can make one.
 * It exports one function, atlas_native_module_entry, which gets the table of the engine and
 * fills in a description: the scripts, their functions, and the numbers of the components each
 * one works on. The engine then calls the function of a script once a tick for each batch of
 * entities that have those components.
 *
 * What holds everywhere:
 * - A text is UTF-8 with its length in bytes. It needs no zero at the end.
 * - A real number is a double, but for a column that asks for a float.
 * - Every function answers a status: ATLAS_OK, or one below zero. What it would have written is
 *   then as it was, and last_error has the words.
 * - A pointer the engine gives is good while the function that got it runs, and no longer.
 * - No C++ exception and no panic may leave a function of a module: the engine cannot catch it,
 *   and the program ends. Catch it inside, and fail the row.
 * - A function of a module may change how the processor rounds or drops small numbers. The engine
 *   runs with its own setting: it puts that back after each function and during each call.
 * - A structure that begins with `size` can grow at its end. The others (AtlasStr, AtlasValue,
 *   AtlasLeaf, AtlasComponent) stay as they are until ATLAS_ABI_MAJOR changes.
 * - The engine opens a library once. A new build needs a new file name to be loaded.
 *
 * It is C11, and C++17 can include it. Only 64-bit machines are supported.
 */
#ifndef ATLAS_H
#define ATLAS_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The major version of the interface: the engine refuses a module of another one. */
#define ATLAS_ABI_MAJOR 1u
/* How many calls this header knows. It rises with each new one. */
#define ATLAS_API_LEVEL 122u
/* The most entities of one batch. */
#define ATLAS_BATCH_ROWS 256u
/* Where each column begins in memory: a multiple of so many bytes. */
#define ATLAS_COLUMN_ALIGN 64u
/* The entity of the one row of a script without components. */
#define ATLAS_NO_ENTITY ((int64_t)-1)

/* What the functions of the interface answer. */
#define ATLAS_OK (0) /* It went well. */
#define ATLAS_ERR_INVALID_ARG (-1) /* An argument is not what the function takes, or the engine refused the call. */
#define ATLAS_ERR_NOT_FOUND (-2) /* The engine has no such call. */
#define ATLAS_ERR_INTERNAL (-6) /* A fault of the engine. */
#define ATLAS_ERR_PANIC (-7) /* Code of the engine or of the module panicked. */
#define ATLAS_ERR_STALE_HANDLE (-8) /* The frame has ended. */
#define ATLAS_ERR_THREAD (-10) /* The frame belongs to another thread, or the call needs a script on one thread. */
#define ATLAS_ERR_VERSION (-11) /* The module and the engine have other versions of the interface. */
#define ATLAS_ERR_PERMISSION (-15) /* The script may not make this call. */

/* What a column holds, for AtlasLeaf. */
#define ATLAS_LEAF_F64 1u /* double */
#define ATLAS_LEAF_F32 2u /* float */
#define ATLAS_LEAF_I32 3u /* int32_t */
#define ATLAS_LEAF_U32 4u /* uint32_t */
#define ATLAS_LEAF_I64 5u /* int64_t */
#define ATLAS_LEAF_U64 6u /* uint64_t */
#define ATLAS_LEAF_BOOL 7u /* uint8_t, 0 or 1 */

/* A text: `length` bytes of UTF-8. `text` may be null when the length is 0. */
typedef struct AtlasStr {
    const char *text;
    uint64_t length;
} AtlasStr;

/* What an AtlasValue holds. */
#define ATLAS_NONE 0u    /* nothing: the answer of a call that gives none */
#define ATLAS_NUMBER 1u  /* as.number */
#define ATLAS_WHOLE 2u   /* as.whole: a whole number, an entity among them */
#define ATLAS_YES_NO 3u  /* as.whole: 0 or 1 */
#define ATLAS_TEXT 4u    /* as.text, of `length` bytes */
#define ATLAS_HANDLE 5u  /* as.handle: what a call gave to name something later */

/* An argument or the answer of a call. A vector is so many numbers, one after another. */
typedef struct AtlasValue {
    uint32_t tag;
    uint32_t length;
    union {
        double number;
        int64_t whole;
        uint64_t handle;
        const char *text;
    } as;
} AtlasValue;

/* The table the engine gives to a module. It stays good while the module is loaded. A later
 * engine adds functions at its end: `size` says how many bytes there are. */
typedef struct AtlasHostApi {
    uint32_t size;
    uint32_t abi_major;
    uint32_t api_level;
    uint32_t reserved;
    /* The number of the call `name` (`input.pressed`) with this shape (`name>bool`), or 0 when
     * the engine has none. Any thread, at any time; ask once and keep it. */
    uint32_t (*find_call)(AtlasStr name, AtlasStr shape);
    /* Makes the call `id` for the row `row` of the batch of `frame`. `answer` has room for
     * `answer_len` values: one when the shape has an answer. Only on the thread that runs the
     * function of the script, and only while it runs. */
    int32_t (*call)(uint64_t frame, uint32_t row, uint32_t id, const AtlasValue *args,
                    uint32_t args_len, AtlasValue *answer, uint32_t answer_len);
    /* Copies the words of the newest refusal on this thread into `text`, `room` bytes at most,
     * and their whole length into `needed`. Either may be null. No zero is put at the end. */
    int32_t (*last_error)(char *text, uint32_t room, uint32_t *needed);
} AtlasHostApi;

/* The entities a function of a script works on. Begin at `first`; before the body of each row
 * write its number to `row`; go on while the row is less than `count`, read again each time: a
 * call may lower it. */
typedef struct AtlasBatch {
    uint32_t size;
    uint32_t count;
    uint32_t first;
    uint32_t row;
    uint64_t frame;
    double dt;               /* seconds of simulated time since the script last ran */
    const int64_t *entities; /* one for each row */
    void *const *columns;    /* one for each leaf of the script, in the order it declares them */
} AtlasBatch;

/* Where a script that failed says why. `text` and `file` are room of the engine: write up to
 * `text_room` and `file_room` bytes, and how many to `text_length` and `file_length`. With no
 * text the reason is the last call that was refused. */
typedef struct AtlasFailure {
    uint32_t size;
    uint32_t line; /* from 1; 0 when it is not known */
    char *text;
    char *file; /* of the line; none for the file of the script */
    uint32_t text_room;
    uint32_t text_length;
    uint32_t file_room;
    uint32_t file_length;
} AtlasFailure;

/* A function of a script. ATLAS_OK when every row ran; any other number when the row in
 * `batch->row` failed. The rows before it stand; nothing of the failed one is kept, and the
 * engine calls again with the rows after it. */
typedef int32_t (*AtlasTick)(AtlasBatch *batch, AtlasFailure *failure);

/* A number, or a yes or no, of a component: one column of the batch. */
typedef struct AtlasLeaf {
    AtlasStr path;  /* `translation.x` */
    uint32_t type;  /* ATLAS_LEAF_... */
    uint32_t write; /* 1 when the column goes back into the component */
} AtlasLeaf;

/* A component a script uses, once in a script, with each of its leaves once. An entity without
 * it is not in the batch. */
typedef struct AtlasComponent {
    AtlasStr name;
    const AtlasLeaf *leaves;
    uint32_t leaves_len;
    uint32_t write; /* 1 when the script may write it */
} AtlasComponent;

/* For `flags`: the entities of the script share nothing, so batches may run at the same time on
 * several threads. */
#define ATLAS_SCRIPT_PARALLEL 1u

/* A script. Without components it runs once a tick, for no entity. */
typedef struct AtlasScript {
    uint32_t size;  /* sizeof(AtlasScript) */
    uint32_t flags;
    AtlasStr file;  /* its file in the project: `scripts/mover.cpp` */
    const AtlasComponent *components;
    uint32_t components_len;
    uint32_t reserved;     /* 0 */
    AtlasTick tick;        /* once a tick; null for none */
    AtlasTick tick_paused; /* while the game is paused; null for none */
} AtlasScript;

/* The description of a module. What it points to has to stay while the module is loaded.
 *
 * Write no more than the `size` bytes the engine gives: an engine older than this header may have
 * less room. The first four fields never move, so write abi_major and api_level first, and
 * answer ATLAS_ERR_VERSION when `size` is less than sizeof(AtlasNativeModuleInfo). */
typedef struct AtlasNativeModuleInfo {
    uint32_t size;      /* in: the bytes the engine has room for; out: sizeof this structure */
    uint32_t abi_major; /* ATLAS_ABI_MAJOR */
    uint32_t api_level; /* ATLAS_API_LEVEL */
    uint32_t scripts_len;
    const AtlasScript *const *scripts;
} AtlasNativeModuleInfo;

/* The one function a module exports. */
typedef int32_t (*AtlasModuleEntry)(const AtlasHostApi *api, AtlasNativeModuleInfo *out);

#if defined(_WIN32)
#define ATLAS_EXPORT __declspec(dllexport)
#else
#define ATLAS_EXPORT __attribute__((visibility("default")))
#endif

/* The table of the engine with the number of each call, kept by the module. */
typedef struct AtlasEngine {
    const AtlasHostApi *api;
    uint32_t numbers[ATLAS_API_LEVEL];
} AtlasEngine;

/* The name and the shape of each call, in the order of the functions below. */
static inline const char *const *atlas_call_names(void)
{
    static const char *const names[2 * ATLAS_API_LEVEL] = {
        "tick.length", ">f64",
        "math.sin", "f64>f64",
        "math.cos", "f64>f64",
        "math.tan", "f64>f64",
        "math.asin", "f64>f64",
        "math.acos", "f64>f64",
        "math.atan", "f64>f64",
        "math.atan2", "f64,f64>f64",
        "math.exp", "f64>f64",
        "math.log", "f64>f64",
        "math.pow", "f64,f64>f64",
        "math.powi", "f64,i32>f64",
        "math.sqrt", "f64>f64",
        "math.abs", "i32>i32",
        "math.abs", "i64>i64",
        "math.abs", "f64>f64",
        "math.floor", "f64>f64",
        "math.ceil", "f64>f64",
        "math.min", "i32,i32>i32",
        "math.min", "i64,i64>i64",
        "math.min", "f64,f64>f64",
        "math.max", "i32,i32>i32",
        "math.max", "i64,i64>i64",
        "math.max", "f64,f64>f64",
        "math.clamp", "i32,i32,i32>i32",
        "math.clamp", "i64,i64,i64>i64",
        "math.clamp", "f64,f64,f64>f64",
        "text.of_int", "i64>text",
        "text.of_float", "f64>text",
        "text.to_float", "text>f64",
        "input.value", "name>f64",
        "input.down", "name>bool",
        "input.pressed", "name>bool",
        "input.released", "name>bool",
        "input.vector", "name,i32>f64",
        "ui.event", "name>bool",
        "ui.show", "name>bool",
        "ui.hide", "name>bool",
        "ui.shown", "name>bool",
        "ui.set_text", "name,text>bool",
        "sound.play", "name>u64",
        "sound.play_at", "name,f64,f64,f64>u64",
        "sound.stop", "u64>",
        "sound.set_volume", "u64,f64>",
        "sound.set_pitch", "u64,f64>",
        "sound.set_position", "u64,f64,f64,f64>",
        "sound.set_bus", "u64,name>",
        "sound.playing", "u64>bool",
        "sound.clip", "u64>i32",
        "save.slot", "name>bool",
        "save.slot_as", "name,name>bool",
        "save.began_from_one", ">bool",
        "save.load", "name>bool",
        "save.delete", "name>bool",
        "save.exists", "name>bool",
        "animation.set_number", "name,f64>",
        "animation.set_flag", "name,bool>",
        "animation.trigger", "name>",
        "entity.play", "name>",
        "entity.rotate_y", "f64>",
        "entity.face", "f64,f64,f64,f64>",
        "random.real", ">f64",
        "random.in_circle", "f64>",
        "random.point", "i32>f64",
        "pointer.hold", "bool>bool",
        "pointer.held", ">bool",
        "values.set_number", "name,f64>bool",
        "values.set_flag", "name,bool>bool",
        "values.number", "name>f64",
        "values.flag", "name>bool",
        "settings.set_number", "name,f64>bool",
        "settings.set_text", "name,name>bool",
        "settings.number", "name>f64",
        "settings.is", "name,name>bool",
        "game.pause", "bool>bool",
        "game.paused", ">bool",
        "game.quit", ">bool",
        "game.restart", ">bool",
        "scene.spawn", "name,f64,f64,f64>i64",
        "scene.despawn", "i64>bool",
        "scene.preload", "name>",
        "body.teleport", "f64,f64,f64>bool",
        "body.teleport_rotated", "f64,f64,f64,f64,f64,f64,f64>bool",
        "body.set_velocity", "f64,f64,f64>",
        "body.set_angular_velocity", "f64,f64,f64>",
        "body.push", "f64,f64,f64>",
        "body.add_force", "f64,f64,f64>",
        "body.velocity", "i32>f64",
        "body.angular_velocity", "i32>f64",
        "character.walk", "f64,f64>",
        "character.walk", "f64,f64,f64>",
        "character.jump", "f64>",
        "character.grounded", ">bool",
        "contacts.count", ">i32",
        "contacts.began", "i32>bool",
        "contacts.ended", "i32>bool",
        "contacts.sensor", "i32>bool",
        "contacts.other", "i32>i64",
        "contacts.other_on", "i32,name>bool",
        "contacts.point", "i32,i32>f64",
        "contacts.normal", "i32,i32>f64",
        "contacts.impulse", "i32>f64",
        "physics.ray", "f64,f64,f64,f64,f64,f64,f64,layers>bool",
        "physics.sphere", "f64,f64,f64,f64,f64,f64,f64,f64,layers>bool",
        "physics.box", "f64,f64,f64,f64,f64,f64,f64,f64,f64,f64,layers>bool",
        "physics.capsule", "f64,f64,f64,f64,f64,f64,f64,f64,f64,layers>bool",
        "physics.hit_entity", ">i64",
        "physics.hit_distance", ">f64",
        "physics.hit_point", "i32>f64",
        "physics.hit_normal", "i32>f64",
        "log.trace", "text>",
        "log.trace", "name,text>",
        "log.debug", "text>",
        "log.debug", "name,text>",
        "log.info", "text>",
        "log.info", "name,text>",
        "log.warning", "text>",
        "log.warning", "name,text>",
        "log.error", "text>",
        "log.error", "name,text>",
        "log.enabled", "name>bool",
        "log.enabled", "name,name>bool",
    };
    return names;
}

/* The text of a string that ends with a zero. */
static inline AtlasStr atlas_str(const char *text)
{
    AtlasStr str;
    str.text = text;
    str.length = 0;
    while (text && text[str.length]) str.length++;
    return str;
}

/* Finds every call. Do it once, in atlas_native_module_entry. A call the engine does not have
 * is refused when it is made. ATLAS_ERR_VERSION for an engine this header is not of. */
static inline int32_t atlas_engine_find(AtlasEngine *engine, const AtlasHostApi *api)
{
    const char *const *names = atlas_call_names();
    uint32_t at;
    if (api->abi_major != ATLAS_ABI_MAJOR || api->size < sizeof(AtlasHostApi))
        return ATLAS_ERR_VERSION;
    engine->api = api;
    for (at = 0; at < ATLAS_API_LEVEL; at++)
        engine->numbers[at] =
            api->find_call(atlas_str(names[2 * at]), atlas_str(names[2 * at + 1]));
    return ATLAS_OK;
}

/* Fails the row that runs with these words; `line` is __LINE__, or 0. Return what it answers.
 * A text that is too long is cut between two characters. */
static inline int32_t atlas_fail(AtlasFailure *failure, const char *text, uint32_t line)
{
    AtlasStr from = atlas_str(text);
    uint32_t length = from.length < failure->text_room ? (uint32_t)from.length : failure->text_room;
    uint32_t at;
    while (length > 0 && length < from.length && ((unsigned char)text[length] & 0xC0) == 0x80)
        length--;
    for (at = 0; at < length; at++) failure->text[at] = text[at];
    failure->text_length = length;
    failure->line = line;
    return ATLAS_ERR_INVALID_ARG;
}

static inline AtlasValue atlas_of_number(double number)
{
    AtlasValue value;
    value.tag = ATLAS_NUMBER;
    value.length = 0;
    value.as.number = number;
    return value;
}

static inline AtlasValue atlas_of_whole(int64_t whole)
{
    AtlasValue value;
    value.tag = ATLAS_WHOLE;
    value.length = 0;
    value.as.whole = whole;
    return value;
}

static inline AtlasValue atlas_of_yes_no(uint8_t yes)
{
    AtlasValue value;
    value.tag = ATLAS_YES_NO;
    value.length = 0;
    value.as.whole = yes ? 1 : 0;
    return value;
}

static inline AtlasValue atlas_of_handle(uint64_t handle)
{
    AtlasValue value;
    value.tag = ATLAS_HANDLE;
    value.length = 0;
    value.as.handle = handle;
    return value;
}

/* A text longer than 4 GB is refused by the engine: its length here is the largest there is. */
static inline AtlasValue atlas_of_text(AtlasStr text)
{
    AtlasValue value;
    value.tag = ATLAS_TEXT;
    value.length = text.length > UINT32_MAX ? UINT32_MAX : (uint32_t)text.length;
    value.as.text = text.text;
    return value;
}

static inline AtlasStr atlas_str_of(const AtlasValue *value)
{
    AtlasStr str;
    str.text = value->as.text;
    str.length = value->length;
    return str;
}

/* Makes the call at `place` of the table for the row that runs. */
static inline int32_t atlas_call(const AtlasEngine *engine, const AtlasBatch *batch,
                                 uint32_t place, const AtlasValue *args, uint32_t args_len,
                                 AtlasValue *answer)
{
    return engine->api->call(batch->frame, batch->row, engine->numbers[place], args, args_len,
                             answer, answer ? 1u : 0u);
}

/*
 * The engine calls. Each function takes the engine of the module and the batch that runs, makes
 * the call for the row in batch->row, and answers a status. On one below zero `answer` is as it
 * was, and the row can go on or fail with it. `answer` may be null.
 */

/* ---- tick ---- */

/*
 * tick.length: The simulated time since the script last ran.
 * - answer: a number, in s.
 * Threads: any.
 */
static inline int32_t atlas_tick_length(const AtlasEngine *engine, const AtlasBatch *batch,
    double *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 0, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- math ---- */

/*
 * math.sin: The sine of an angle, the same bits on every machine.
 * - angle: a number, in rad.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_sin(const AtlasEngine *engine, const AtlasBatch *batch,
    double angle, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(angle);
    status = atlas_call(engine, batch, 1, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.cos: The cosine of an angle, the same bits on every machine.
 * - angle: a number, in rad.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_cos(const AtlasEngine *engine, const AtlasBatch *batch,
    double angle, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(angle);
    status = atlas_call(engine, batch, 2, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.tan: The tangent of an angle.
 * - angle: a number, in rad.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_tan(const AtlasEngine *engine, const AtlasBatch *batch,
    double angle, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(angle);
    status = atlas_call(engine, batch, 3, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.asin: The angle of a sine, from -pi/2 to pi/2; `NaN` outside -1 to 1.
 * - sine: a number.
 * - answer: a number, in rad.
 * Threads: any.
 */
static inline int32_t atlas_math_asin(const AtlasEngine *engine, const AtlasBatch *batch,
    double sine, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(sine);
    status = atlas_call(engine, batch, 4, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.acos: The angle of a cosine, from 0 to pi; `NaN` outside -1 to 1.
 * - cosine: a number.
 * - answer: a number, in rad.
 * Threads: any.
 */
static inline int32_t atlas_math_acos(const AtlasEngine *engine, const AtlasBatch *batch,
    double cosine, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(cosine);
    status = atlas_call(engine, batch, 5, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.atan: The angle of a tangent, from -pi/2 to pi/2.
 * - tangent: a number.
 * - answer: a number, in rad.
 * Threads: any.
 */
static inline int32_t atlas_math_atan(const AtlasEngine *engine, const AtlasBatch *batch,
    double tangent, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(tangent);
    status = atlas_call(engine, batch, 6, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.atan2: The angle of the point (x, y) from the x axis, from -pi to pi.
 * - y: a number.
 * - x: a number.
 * - answer: a number, in rad.
 * Threads: any.
 */
static inline int32_t atlas_math_atan2(const AtlasEngine *engine, const AtlasBatch *batch,
    double y, double x, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(y);
    args[1] = atlas_of_number(x);
    status = atlas_call(engine, batch, 7, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.exp: The number e raised to a power.
 * - power: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_exp(const AtlasEngine *engine, const AtlasBatch *batch,
    double power, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(power);
    status = atlas_call(engine, batch, 8, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.log: The natural logarithm; `NaN` below zero.
 * - value: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_log(const AtlasEngine *engine, const AtlasBatch *batch,
    double value, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    status = atlas_call(engine, batch, 9, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.pow: A number raised to a power, as `**` between numbers.
 * - base: a number.
 * - power: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_pow(const AtlasEngine *engine, const AtlasBatch *batch,
    double base, double power, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(base);
    args[1] = atlas_of_number(power);
    status = atlas_call(engine, batch, 10, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.powi: A number raised to a whole power by multiplying it, as `**` by an integer.
 * - base: a number.
 * - power: a whole number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_powi(const AtlasEngine *engine, const AtlasBatch *batch,
    double base, int32_t power, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(base);
    args[1] = atlas_of_whole(power);
    status = atlas_call(engine, batch, 11, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.sqrt: The square root, to the nearest number; `NaN` below zero.
 * - value: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_sqrt(const AtlasEngine *engine, const AtlasBatch *batch,
    double value, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    status = atlas_call(engine, batch, 12, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.abs: An integer without its sign; the smallest one stays as it is, as `-x` leaves
 *   it.
 * - value: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_abs_i32(const AtlasEngine *engine, const AtlasBatch *batch,
    int32_t value, int32_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(value);
    status = atlas_call(engine, batch, 13, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (int32_t)out.as.whole;
    return status;
}

/*
 * math.abs: An integer without its sign; the smallest one stays as it is, as `-x` leaves
 *   it.
 * - value: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_abs_i64(const AtlasEngine *engine, const AtlasBatch *batch,
    int64_t value, int64_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(value);
    status = atlas_call(engine, batch, 14, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * math.abs: A number without its sign.
 * - value: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_abs_f64(const AtlasEngine *engine, const AtlasBatch *batch,
    double value, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    status = atlas_call(engine, batch, 15, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.floor: The greatest whole number that is not above a number.
 * - value: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_floor(const AtlasEngine *engine, const AtlasBatch *batch,
    double value, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    status = atlas_call(engine, batch, 16, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.ceil: The least whole number that is not below a number.
 * - value: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_ceil(const AtlasEngine *engine, const AtlasBatch *batch,
    double value, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    status = atlas_call(engine, batch, 17, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.min: The lower of two integers.
 * - a: a whole number.
 * - b: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_min_i32(const AtlasEngine *engine, const AtlasBatch *batch,
    int32_t a, int32_t b, int32_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(a);
    args[1] = atlas_of_whole(b);
    status = atlas_call(engine, batch, 18, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (int32_t)out.as.whole;
    return status;
}

/*
 * math.min: The lower of two integers.
 * - a: a whole number.
 * - b: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_min_i64(const AtlasEngine *engine, const AtlasBatch *batch,
    int64_t a, int64_t b, int64_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(a);
    args[1] = atlas_of_whole(b);
    status = atlas_call(engine, batch, 19, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * math.min: The lower of two numbers: `NaN` if one is, and -0 is below 0.
 * - a: a number.
 * - b: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_min_f64(const AtlasEngine *engine, const AtlasBatch *batch,
    double a, double b, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(a);
    args[1] = atlas_of_number(b);
    status = atlas_call(engine, batch, 20, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.max: The higher of two integers.
 * - a: a whole number.
 * - b: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_max_i32(const AtlasEngine *engine, const AtlasBatch *batch,
    int32_t a, int32_t b, int32_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(a);
    args[1] = atlas_of_whole(b);
    status = atlas_call(engine, batch, 21, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (int32_t)out.as.whole;
    return status;
}

/*
 * math.max: The higher of two integers.
 * - a: a whole number.
 * - b: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_max_i64(const AtlasEngine *engine, const AtlasBatch *batch,
    int64_t a, int64_t b, int64_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(a);
    args[1] = atlas_of_whole(b);
    status = atlas_call(engine, batch, 22, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * math.max: The higher of two numbers: `NaN` if one is, and 0 is above -0.
 * - a: a number.
 * - b: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_max_f64(const AtlasEngine *engine, const AtlasBatch *batch,
    double a, double b, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(a);
    args[1] = atlas_of_number(b);
    status = atlas_call(engine, batch, 23, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * math.clamp: An integer kept between two; `high` when `low` is above it.
 * - value: a whole number.
 * - low: a whole number.
 * - high: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_clamp_i32(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t value, int32_t low, int32_t high, int32_t *answer)
{
    AtlasValue args[3];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(value);
    args[1] = atlas_of_whole(low);
    args[2] = atlas_of_whole(high);
    status = atlas_call(engine, batch, 24, args, 3, &out);
    if (status == ATLAS_OK && answer) *answer = (int32_t)out.as.whole;
    return status;
}

/*
 * math.clamp: An integer kept between two; `high` when `low` is above it.
 * - value: a whole number.
 * - low: a whole number.
 * - high: a whole number.
 * - answer: a whole number.
 * Threads: any.
 */
static inline int32_t atlas_math_clamp_i64(const AtlasEngine *engine,
    const AtlasBatch *batch, int64_t value, int64_t low, int64_t high, int64_t *answer)
{
    AtlasValue args[3];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(value);
    args[1] = atlas_of_whole(low);
    args[2] = atlas_of_whole(high);
    status = atlas_call(engine, batch, 25, args, 3, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * math.clamp: A number kept between two; `high` when `low` is above it, `NaN` if one of the
 *   three is.
 * - value: a number.
 * - low: a number.
 * - high: a number.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_math_clamp_f64(const AtlasEngine *engine,
    const AtlasBatch *batch, double value, double low, double high, double *answer)
{
    AtlasValue args[3];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    args[1] = atlas_of_number(low);
    args[2] = atlas_of_number(high);
    status = atlas_call(engine, batch, 26, args, 3, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- text ---- */

/*
 * text.of_int: The text of an integer.
 * - value: a whole number.
 * - answer: a text of the engine, good until the next call has its arguments.
 * Threads: any.
 */
static inline int32_t atlas_text_of_int(const AtlasEngine *engine, const AtlasBatch *batch,
    int64_t value, AtlasStr *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(value);
    status = atlas_call(engine, batch, 27, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = atlas_str_of(&out);
    return status;
}

/*
 * text.of_float: The shortest text that `float_of_text` reads back as the same number:
 *   `2.0`, `0.1`, `1e21`.
 * - value: a number.
 * - answer: a text of the engine, good until the next call has its arguments.
 * Threads: any.
 */
static inline int32_t atlas_text_of_float(const AtlasEngine *engine, const AtlasBatch *batch,
    double value, AtlasStr *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(value);
    status = atlas_call(engine, batch, 28, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = atlas_str_of(&out);
    return status;
}

/*
 * text.to_float: The number a text is; a text that is none ends the call.
 * - text: a text.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_text_to_float(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr text, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(text);
    status = atlas_call(engine, batch, 29, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- input ---- */

/*
 * input.value: The value of an action in the tick, after its dead zone.
 * - action: a name.
 * - answer: a number.
 * Threads: any.
 */
static inline int32_t atlas_input_value(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr action, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(action);
    status = atlas_call(engine, batch, 30, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * input.down: Whether an action is held.
 * - action: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: any.
 */
static inline int32_t atlas_input_down(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr action, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(action);
    status = atlas_call(engine, batch, 31, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * input.pressed: Whether an action went down since the tick before.
 * - action: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: any.
 */
static inline int32_t atlas_input_pressed(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr action, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(action);
    status = atlas_call(engine, batch, 32, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * input.released: Whether an action went up since the tick before.
 * - action: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: any.
 */
static inline int32_t atlas_input_released(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr action, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(action);
    status = atlas_call(engine, batch, 33, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * input.vector: A vector of the input map in the tick along an axis: 0 to the right, 1
 *   forward.
 * - vector: a name.
 * - axis: a whole number.
 * - answer: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_input_vector(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr vector, int32_t axis, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(vector);
    args[1] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 34, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- ui ---- */

/*
 * ui.event: Whether a button of the interface raised this event in the tick.
 * - event: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: any.
 */
static inline int32_t atlas_ui_event(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr event, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(event);
    status = atlas_call(engine, batch, 35, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * ui.show: Shows a screen when the call ends well; whether there is such a screen.
 * - screen: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_ui_show(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr screen, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(screen);
    status = atlas_call(engine, batch, 36, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * ui.hide: Hides a screen when the call ends well; whether there is such a screen.
 * - screen: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_ui_hide(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr screen, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(screen);
    status = atlas_call(engine, batch, 37, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * ui.shown: Whether a screen is shown.
 * - screen: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_ui_shown(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr screen, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(screen);
    status = atlas_call(engine, batch, 38, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * ui.set_text: Gives a label or a button without a binding its text, by its key or its key
 *   path, in every screen that has it; whether there is one.
 * - label: a name.
 * - text: a text.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_ui_set_text(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr label, AtlasStr text, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(label);
    args[1] = atlas_of_text(text);
    status = atlas_call(engine, batch, 39, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- sound ---- */

/*
 * sound.play: Plays a sound file or a sound asset; its handle.
 * - sound: a name.
 * - answer: a handle.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_play(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr sound, uint64_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(sound);
    status = atlas_call(engine, batch, 40, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.handle;
    return status;
}

/*
 * sound.play_at: Plays a sound at a place in the world; its handle.
 * - sound: a name.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - answer: a handle.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_play_at(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr sound, double x, double y, double z, uint64_t *answer)
{
    AtlasValue args[4];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(sound);
    args[1] = atlas_of_number(x);
    args[2] = atlas_of_number(y);
    args[3] = atlas_of_number(z);
    status = atlas_call(engine, batch, 41, args, 4, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.handle;
    return status;
}

/*
 * sound.stop: Stops a sound.
 * - handle: a handle.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_stop(const AtlasEngine *engine, const AtlasBatch *batch,
    uint64_t handle)
{
    AtlasValue args[1];
    args[0] = atlas_of_handle(handle);
    return atlas_call(engine, batch, 42, args, 1, 0);
}

/*
 * sound.set_volume: Sets the volume of a sound; 1 is as recorded.
 * - handle: a handle.
 * - volume: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_set_volume(const AtlasEngine *engine,
    const AtlasBatch *batch, uint64_t handle, double volume)
{
    AtlasValue args[2];
    args[0] = atlas_of_handle(handle);
    args[1] = atlas_of_number(volume);
    return atlas_call(engine, batch, 43, args, 2, 0);
}

/*
 * sound.set_pitch: Sets the speed a sound plays at; 1 is as recorded.
 * - handle: a handle.
 * - pitch: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_set_pitch(const AtlasEngine *engine,
    const AtlasBatch *batch, uint64_t handle, double pitch)
{
    AtlasValue args[2];
    args[0] = atlas_of_handle(handle);
    args[1] = atlas_of_number(pitch);
    return atlas_call(engine, batch, 44, args, 2, 0);
}

/*
 * sound.set_position: Moves a sound to a place in the world.
 * - handle: a handle.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_set_position(const AtlasEngine *engine,
    const AtlasBatch *batch, uint64_t handle, double x, double y, double z)
{
    AtlasValue args[4];
    args[0] = atlas_of_handle(handle);
    args[1] = atlas_of_number(x);
    args[2] = atlas_of_number(y);
    args[3] = atlas_of_number(z);
    return atlas_call(engine, batch, 45, args, 4, 0);
}

/*
 * sound.set_bus: Sends a sound to a bus of the mixer.
 * - handle: a handle.
 * - bus: a name.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_set_bus(const AtlasEngine *engine, const AtlasBatch *batch,
    uint64_t handle, AtlasStr bus)
{
    AtlasValue args[2];
    args[0] = atlas_of_handle(handle);
    args[1] = atlas_of_text(bus);
    return atlas_call(engine, batch, 46, args, 2, 0);
}

/*
 * sound.playing: Whether a sound has not ended, by its simulated length: the same in a
 *   replay.
 * - handle: a handle.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_playing(const AtlasEngine *engine, const AtlasBatch *batch,
    uint64_t handle, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_handle(handle);
    status = atlas_call(engine, batch, 47, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * sound.clip: The clip of its sound asset a sound chose; -1 when it is not known.
 * - handle: a handle.
 * - answer: a whole number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_sound_clip(const AtlasEngine *engine, const AtlasBatch *batch,
    uint64_t handle, int32_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_handle(handle);
    status = atlas_call(engine, batch, 48, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (int32_t)out.as.whole;
    return status;
}

/* ---- save ---- */

/*
 * save.slot: Saves the whole run to a slot; whether the run takes the request.
 * - slot: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_save_slot(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr slot, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(slot);
    status = atlas_call(engine, batch, 49, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * save.slot_as: Saves to a slot what a save kind of the project keeps; `false` for an
 *   unknown kind.
 * - slot: a name.
 * - kind: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_save_slot_as(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr slot, AtlasStr kind, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(slot);
    args[1] = atlas_of_text(kind);
    status = atlas_call(engine, batch, 50, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * save.began_from_one: Whether the run, as it stands, began from the load of a save.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_save_began_from_one(const AtlasEngine *engine,
    const AtlasBatch *batch, uint8_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 51, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * save.load: Loads the save of a slot; `false` for a slot without one.
 * - slot: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_save_load(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr slot, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(slot);
    status = atlas_call(engine, batch, 52, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * save.delete: Deletes every file of a slot; whether the run takes the request.
 * - slot: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_save_delete(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr slot, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(slot);
    status = atlas_call(engine, batch, 53, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * save.exists: Whether a slot has a save.
 * - slot: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_save_exists(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr slot, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(slot);
    status = atlas_call(engine, batch, 54, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- animation ---- */

/*
 * animation.set_number: Sets a number of the animation graph.
 * - parameter: a name.
 * - value: a number.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_animation_set_number(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr parameter, double value)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(parameter);
    args[1] = atlas_of_number(value);
    return atlas_call(engine, batch, 55, args, 2, 0);
}

/*
 * animation.set_flag: Sets a flag of the animation graph.
 * - parameter: a name.
 * - value: yes or no, 1 or 0.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_animation_set_flag(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr parameter, uint8_t value)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(parameter);
    args[1] = atlas_of_yes_no(value);
    return atlas_call(engine, batch, 56, args, 2, 0);
}

/*
 * animation.trigger: Pulls a trigger of the animation graph.
 * - parameter: a name.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_animation_trigger(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr parameter)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(parameter);
    return atlas_call(engine, batch, 57, args, 1, 0);
}

/* ---- entity ---- */

/*
 * entity.play: Plays a clip of the Animator of the entity from its start.
 * - clip: a name.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_entity_play(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr clip)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(clip);
    return atlas_call(engine, batch, 58, args, 1, 0);
}

/*
 * entity.rotate_y: Turns the entity about the vertical of its parent, to the left for a
 *   positive angle.
 * - angle: a number, in rad.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_entity_rotate_y(const AtlasEngine *engine,
    const AtlasBatch *batch, double angle)
{
    AtlasValue args[1];
    args[0] = atlas_of_number(angle);
    return atlas_call(engine, batch, 59, args, 1, 0);
}

/*
 * entity.face: Turns the entity as entity_rotate_y does until its front (-z) is along a
 *   direction of the world, by an angle at most.
 * - x: a number.
 * - y: a number.
 * - z: a number.
 * - turn: a number, in rad.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_entity_face(const AtlasEngine *engine, const AtlasBatch *batch,
    double x, double y, double z, double turn)
{
    AtlasValue args[4];
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    args[3] = atlas_of_number(turn);
    return atlas_call(engine, batch, 60, args, 4, 0);
}

/* ---- random ---- */

/*
 * random.real: The next random number of the call, from 0 up to 1 without it.
 * - answer: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_random_real(const AtlasEngine *engine, const AtlasBatch *batch,
    double *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 61, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * random.in_circle: Draws a random place on the ground within a distance of the origin,
 *   which random_point reads.
 * - radius: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_random_in_circle(const AtlasEngine *engine,
    const AtlasBatch *batch, double radius)
{
    AtlasValue args[1];
    args[0] = atlas_of_number(radius);
    return atlas_call(engine, batch, 62, args, 1, 0);
}

/*
 * random.point: The place random_in_circle drew last in the call, along an axis (0, 1, 2
 *   for x, y, z).
 * - axis: a whole number.
 * - answer: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_random_point(const AtlasEngine *engine, const AtlasBatch *batch,
    int32_t axis, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 63, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- pointer ---- */

/*
 * pointer.hold: Hides the mouse pointer and holds it in place, or lets it go; whether it is
 *   held now.
 * - hold: yes or no, 1 or 0.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_pointer_hold(const AtlasEngine *engine, const AtlasBatch *batch,
    uint8_t hold, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_yes_no(hold);
    status = atlas_call(engine, batch, 64, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * pointer.held: Whether the mouse pointer is held.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_pointer_held(const AtlasEngine *engine, const AtlasBatch *batch,
    uint8_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 65, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- values ---- */

/*
 * values.set_number: Sets a number of the game when the call ends well; whether it was
 *   taken.
 * - name: a name.
 * - value: a number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_values_set_number(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr name, double value, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    args[1] = atlas_of_number(value);
    status = atlas_call(engine, batch, 66, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * values.set_flag: Sets a flag of the game when the call ends well; whether it was taken.
 * - name: a name.
 * - value: yes or no, 1 or 0.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_values_set_flag(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr name, uint8_t value, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    args[1] = atlas_of_yes_no(value);
    status = atlas_call(engine, batch, 67, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * values.number: A number of the game at the start of the call; 0 when it was never set.
 * - name: a name.
 * - answer: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_values_number(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr name, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    status = atlas_call(engine, batch, 68, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * values.flag: A flag of the game at the start of the call; `false` when it was never set.
 * - name: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_values_flag(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr name, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    status = atlas_call(engine, batch, 69, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- settings ---- */

/*
 * settings.set_number: Changes a setting that holds a number when the call ends well;
 *   whether it was taken.
 * - name: a name.
 * - value: a number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_settings_set_number(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr name, double value, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    args[1] = atlas_of_number(value);
    status = atlas_call(engine, batch, 70, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * settings.set_text: Changes a setting that holds the name of a choice when the call ends
 *   well; whether it was taken.
 * - name: a name.
 * - text: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_settings_set_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr name, AtlasStr text, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    args[1] = atlas_of_text(text);
    status = atlas_call(engine, batch, 71, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * settings.number: The number a setting holds; 0 for a text or no such setting.
 * - name: a name.
 * - answer: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_settings_number(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr name, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    status = atlas_call(engine, batch, 72, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * settings.is: Whether a setting holds this text.
 * - name: a name.
 * - text: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_settings_is(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr name, AtlasStr text, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(name);
    args[1] = atlas_of_text(text);
    status = atlas_call(engine, batch, 73, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- game ---- */

/*
 * game.pause: Pauses the game or goes on, from the next tick; whether the run can pause.
 * - pause: yes or no, 1 or 0.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_game_pause(const AtlasEngine *engine, const AtlasBatch *batch,
    uint8_t pause, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_yes_no(pause);
    status = atlas_call(engine, batch, 74, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * game.paused: Whether this tick is paused.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_game_paused(const AtlasEngine *engine, const AtlasBatch *batch,
    uint8_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 75, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * game.quit: Ends the run after this tick; whether the run can end.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_game_quit(const AtlasEngine *engine, const AtlasBatch *batch,
    uint8_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 76, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * game.restart: Starts the game again as at the start of the run, after this tick and its
 *   saves; whether the run can.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_game_restart(const AtlasEngine *engine, const AtlasBatch *batch,
    uint8_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 77, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- scene ---- */

/*
 * scene.spawn: Makes a prefab at a place; the id of its first entity, or -1 when it is
 *   refused.
 * - prefab: a name.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - answer: a whole number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_scene_spawn(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr prefab, double x, double y, double z, int64_t *answer)
{
    AtlasValue args[4];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(prefab);
    args[1] = atlas_of_number(x);
    args[2] = atlas_of_number(y);
    args[3] = atlas_of_number(z);
    status = atlas_call(engine, batch, 78, args, 4, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * scene.despawn: Takes an entity and everything under it away; whether the request was
 *   taken.
 * - entity: a whole number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_scene_despawn(const AtlasEngine *engine, const AtlasBatch *batch,
    int64_t entity, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(entity);
    status = atlas_call(engine, batch, 79, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * scene.preload: Loads the models and the pictures of a prefab before its first spawn.
 * - prefab: a name.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_scene_preload(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr prefab)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(prefab);
    return atlas_call(engine, batch, 80, args, 1, 0);
}

/* ---- body ---- */

/*
 * body.teleport: Moves the body to a place at once, its velocity cleared; whether it was
 *   taken.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_teleport(const AtlasEngine *engine, const AtlasBatch *batch,
    double x, double y, double z, uint8_t *answer)
{
    AtlasValue args[3];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    status = atlas_call(engine, batch, 81, args, 3, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * body.teleport_rotated: Moves and turns the body at once, by a unit quaternion; whether it
 *   was taken.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - qx: a number.
 * - qy: a number.
 * - qz: a number.
 * - qw: a number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_teleport_rotated(const AtlasEngine *engine,
    const AtlasBatch *batch, double x, double y, double z, double qx, double qy, double qz,
    double qw, uint8_t *answer)
{
    AtlasValue args[7];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    args[3] = atlas_of_number(qx);
    args[4] = atlas_of_number(qy);
    args[5] = atlas_of_number(qz);
    args[6] = atlas_of_number(qw);
    status = atlas_call(engine, batch, 82, args, 7, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * body.set_velocity: Sets the velocity of the body.
 * - x: a number, in m/s.
 * - y: a number, in m/s.
 * - z: a number, in m/s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_set_velocity(const AtlasEngine *engine,
    const AtlasBatch *batch, double x, double y, double z)
{
    AtlasValue args[3];
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    return atlas_call(engine, batch, 83, args, 3, 0);
}

/*
 * body.set_angular_velocity: Sets the angular velocity of the body.
 * - x: a number, in rad/s.
 * - y: a number, in rad/s.
 * - z: a number, in rad/s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_set_angular_velocity(const AtlasEngine *engine,
    const AtlasBatch *batch, double x, double y, double z)
{
    AtlasValue args[3];
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    return atlas_call(engine, batch, 84, args, 3, 0);
}

/*
 * body.push: Pushes the body at its centre of mass, once.
 * - x: a number, in N s.
 * - y: a number, in N s.
 * - z: a number, in N s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_push(const AtlasEngine *engine, const AtlasBatch *batch,
    double x, double y, double z)
{
    AtlasValue args[3];
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    return atlas_call(engine, batch, 85, args, 3, 0);
}

/*
 * body.add_force: Pushes the body during the next step.
 * - x: a number, in N.
 * - y: a number, in N.
 * - z: a number, in N.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_add_force(const AtlasEngine *engine,
    const AtlasBatch *batch, double x, double y, double z)
{
    AtlasValue args[3];
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    return atlas_call(engine, batch, 86, args, 3, 0);
}

/*
 * body.velocity: The velocity of the body along an axis (0, 1, 2 for x, y, z).
 * - axis: a whole number.
 * - answer: a number, in m/s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_velocity(const AtlasEngine *engine, const AtlasBatch *batch,
    int32_t axis, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 87, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * body.angular_velocity: The angular velocity of the body along an axis.
 * - axis: a whole number.
 * - answer: a number, in rad/s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_body_angular_velocity(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t axis, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 88, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- character ---- */

/*
 * character.walk: Walks the character along its own right and front.
 * - right: a number, in m/s.
 * - forward: a number, in m/s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_character_walk_right_forward(const AtlasEngine *engine,
    const AtlasBatch *batch, double right, double forward)
{
    AtlasValue args[2];
    args[0] = atlas_of_number(right);
    args[1] = atlas_of_number(forward);
    return atlas_call(engine, batch, 89, args, 2, 0);
}

/*
 * character.walk: Walks the character along the axes of the world; what is upwards does not
 *   count.
 * - x: a number, in m/s.
 * - y: a number, in m/s.
 * - z: a number, in m/s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_character_walk_x_y_z(const AtlasEngine *engine,
    const AtlasBatch *batch, double x, double y, double z)
{
    AtlasValue args[3];
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    return atlas_call(engine, batch, 90, args, 3, 0);
}

/*
 * character.jump: Jumps with the character as high as this, when it stands on something.
 * - height: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_character_jump(const AtlasEngine *engine,
    const AtlasBatch *batch, double height)
{
    AtlasValue args[1];
    args[0] = atlas_of_number(height);
    return atlas_call(engine, batch, 91, args, 1, 0);
}

/*
 * character.grounded: Whether the character stood on something after the newest step.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_character_grounded(const AtlasEngine *engine,
    const AtlasBatch *batch, uint8_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 92, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/* ---- contacts ---- */

/*
 * contacts.count: How many contacts the entity has.
 * - answer: a whole number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_count(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 93, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = (int32_t)out.as.whole;
    return status;
}

/*
 * contacts.began: Whether a contact began in the step.
 * - index: a whole number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_began(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    status = atlas_call(engine, batch, 94, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * contacts.ended: Whether a contact ended in the step.
 * - index: a whole number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_ended(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    status = atlas_call(engine, batch, 95, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * contacts.sensor: Whether a contact only senses.
 * - index: a whole number.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_sensor(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    status = atlas_call(engine, batch, 96, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * contacts.other: The id of the other entity of a contact.
 * - index: a whole number.
 * - answer: a whole number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_other(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, int64_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    status = atlas_call(engine, batch, 97, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * contacts.other_on: Whether the other entity of a contact is on a collision layer.
 * - index: a whole number.
 * - layer: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_other_on(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, AtlasStr layer, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    args[1] = atlas_of_text(layer);
    status = atlas_call(engine, batch, 98, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * contacts.point: The place of a contact in the world along an axis.
 * - index: a whole number.
 * - axis: a whole number.
 * - answer: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_point(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, int32_t axis, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    args[1] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 99, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * contacts.normal: The unit normal of a contact, from the other entity towards this one,
 *   along an axis.
 * - index: a whole number.
 * - axis: a whole number.
 * - answer: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_normal(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, int32_t axis, double *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    args[1] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 100, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * contacts.impulse: The impulse of a contact in the step.
 * - index: a whole number.
 * - answer: a number, in N s.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_contacts_impulse(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t index, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(index);
    status = atlas_call(engine, batch, 101, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- physics ---- */

/*
 * physics.ray: Casts a point along a direction; whether it hit a body of the layers.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - dx: a number.
 * - dy: a number.
 * - dz: a number.
 * - distance: a number, in m.
 * - layers: names of collision layers with commas between, empty for all.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_ray(const AtlasEngine *engine, const AtlasBatch *batch,
    double x, double y, double z, double dx, double dy, double dz, double distance,
    AtlasStr layers, uint8_t *answer)
{
    AtlasValue args[8];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(x);
    args[1] = atlas_of_number(y);
    args[2] = atlas_of_number(z);
    args[3] = atlas_of_number(dx);
    args[4] = atlas_of_number(dy);
    args[5] = atlas_of_number(dz);
    args[6] = atlas_of_number(distance);
    args[7] = atlas_of_text(layers);
    status = atlas_call(engine, batch, 102, args, 8, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * physics.sphere: Casts a sphere along a direction; whether it hit a body of the layers.
 * - radius: a number, in m.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - dx: a number.
 * - dy: a number.
 * - dz: a number.
 * - distance: a number, in m.
 * - layers: names of collision layers with commas between, empty for all.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_sphere(const AtlasEngine *engine,
    const AtlasBatch *batch, double radius, double x, double y, double z, double dx,
    double dy, double dz, double distance, AtlasStr layers, uint8_t *answer)
{
    AtlasValue args[9];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(radius);
    args[1] = atlas_of_number(x);
    args[2] = atlas_of_number(y);
    args[3] = atlas_of_number(z);
    args[4] = atlas_of_number(dx);
    args[5] = atlas_of_number(dy);
    args[6] = atlas_of_number(dz);
    args[7] = atlas_of_number(distance);
    args[8] = atlas_of_text(layers);
    status = atlas_call(engine, batch, 103, args, 9, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * physics.box: Casts a box of these half sizes along a direction; whether it hit a body of
 *   the layers.
 * - hx: a number, in m.
 * - hy: a number, in m.
 * - hz: a number, in m.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - dx: a number.
 * - dy: a number.
 * - dz: a number.
 * - distance: a number, in m.
 * - layers: names of collision layers with commas between, empty for all.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_box(const AtlasEngine *engine, const AtlasBatch *batch,
    double hx, double hy, double hz, double x, double y, double z, double dx, double dy,
    double dz, double distance, AtlasStr layers, uint8_t *answer)
{
    AtlasValue args[11];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(hx);
    args[1] = atlas_of_number(hy);
    args[2] = atlas_of_number(hz);
    args[3] = atlas_of_number(x);
    args[4] = atlas_of_number(y);
    args[5] = atlas_of_number(z);
    args[6] = atlas_of_number(dx);
    args[7] = atlas_of_number(dy);
    args[8] = atlas_of_number(dz);
    args[9] = atlas_of_number(distance);
    args[10] = atlas_of_text(layers);
    status = atlas_call(engine, batch, 104, args, 11, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * physics.capsule: Casts an upright capsule along a direction; whether it hit a body of the
 *   layers.
 * - half_height: a number, in m.
 * - radius: a number, in m.
 * - x: a number, in m.
 * - y: a number, in m.
 * - z: a number, in m.
 * - dx: a number.
 * - dy: a number.
 * - dz: a number.
 * - distance: a number, in m.
 * - layers: names of collision layers with commas between, empty for all.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_capsule(const AtlasEngine *engine,
    const AtlasBatch *batch, double half_height, double radius, double x, double y, double z,
    double dx, double dy, double dz, double distance, AtlasStr layers, uint8_t *answer)
{
    AtlasValue args[10];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_number(half_height);
    args[1] = atlas_of_number(radius);
    args[2] = atlas_of_number(x);
    args[3] = atlas_of_number(y);
    args[4] = atlas_of_number(z);
    args[5] = atlas_of_number(dx);
    args[6] = atlas_of_number(dy);
    args[7] = atlas_of_number(dz);
    args[8] = atlas_of_number(distance);
    args[9] = atlas_of_text(layers);
    status = atlas_call(engine, batch, 105, args, 10, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * physics.hit_entity: The id of the entity the last cast hit.
 * - answer: a whole number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_hit_entity(const AtlasEngine *engine,
    const AtlasBatch *batch, int64_t *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 106, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.whole;
    return status;
}

/*
 * physics.hit_distance: How far the last cast went.
 * - answer: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_hit_distance(const AtlasEngine *engine,
    const AtlasBatch *batch, double *answer)
{
    AtlasValue out;
    int32_t status;
    status = atlas_call(engine, batch, 107, 0, 0, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * physics.hit_point: The place the last cast hit, along an axis.
 * - axis: a whole number.
 * - answer: a number, in m.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_hit_point(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t axis, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 108, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/*
 * physics.hit_normal: The unit normal of the surface the last cast hit, along an axis.
 * - axis: a whole number.
 * - answer: a number.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_physics_hit_normal(const AtlasEngine *engine,
    const AtlasBatch *batch, int32_t axis, double *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_whole(axis);
    status = atlas_call(engine, batch, 109, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = out.as.number;
    return status;
}

/* ---- log ---- */

/*
 * log.trace: Writes a line of the level trace.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_trace_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr text)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(text);
    return atlas_call(engine, batch, 110, args, 1, 0);
}

/*
 * log.trace: Writes a line of the level trace in a category.
 * - category: a name.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_trace_category_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr category, AtlasStr text)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(category);
    args[1] = atlas_of_text(text);
    return atlas_call(engine, batch, 111, args, 2, 0);
}

/*
 * log.debug: Writes a line of the level debug.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_debug_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr text)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(text);
    return atlas_call(engine, batch, 112, args, 1, 0);
}

/*
 * log.debug: Writes a line of the level debug in a category.
 * - category: a name.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_debug_category_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr category, AtlasStr text)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(category);
    args[1] = atlas_of_text(text);
    return atlas_call(engine, batch, 113, args, 2, 0);
}

/*
 * log.info: Writes a line of the level info.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_info_text(const AtlasEngine *engine, const AtlasBatch *batch,
    AtlasStr text)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(text);
    return atlas_call(engine, batch, 114, args, 1, 0);
}

/*
 * log.info: Writes a line of the level info in a category.
 * - category: a name.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_info_category_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr category, AtlasStr text)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(category);
    args[1] = atlas_of_text(text);
    return atlas_call(engine, batch, 115, args, 2, 0);
}

/*
 * log.warning: Writes a line of the level warning.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_warning_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr text)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(text);
    return atlas_call(engine, batch, 116, args, 1, 0);
}

/*
 * log.warning: Writes a line of the level warning in a category.
 * - category: a name.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_warning_category_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr category, AtlasStr text)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(category);
    args[1] = atlas_of_text(text);
    return atlas_call(engine, batch, 117, args, 2, 0);
}

/*
 * log.error: Writes a line of the level error.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_error_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr text)
{
    AtlasValue args[1];
    args[0] = atlas_of_text(text);
    return atlas_call(engine, batch, 118, args, 1, 0);
}

/*
 * log.error: Writes a line of the level error in a category.
 * - category: a name.
 * - text: a text.
 * Threads: any. It is done when the batch ends, if the row does not fail.
 */
static inline int32_t atlas_log_error_category_text(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr category, AtlasStr text)
{
    AtlasValue args[2];
    args[0] = atlas_of_text(category);
    args[1] = atlas_of_text(text);
    return atlas_call(engine, batch, 119, args, 2, 0);
}

/*
 * log.enabled: Whether a line of a level would be written now.
 * - level: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_log_enabled_level(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr level, uint8_t *answer)
{
    AtlasValue args[1];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(level);
    status = atlas_call(engine, batch, 120, args, 1, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

/*
 * log.enabled: Whether a line of a level would be written now in a category.
 * - level: a name.
 * - category: a name.
 * - answer: yes or no, 1 or 0.
 * Threads: one, so a parallel script is refused. The batch ends after this row.
 */
static inline int32_t atlas_log_enabled_level_category(const AtlasEngine *engine,
    const AtlasBatch *batch, AtlasStr level, AtlasStr category, uint8_t *answer)
{
    AtlasValue args[2];
    AtlasValue out;
    int32_t status;
    args[0] = atlas_of_text(level);
    args[1] = atlas_of_text(category);
    status = atlas_call(engine, batch, 121, args, 2, &out);
    if (status == ATLAS_OK && answer) *answer = (uint8_t)out.as.whole;
    return status;
}

#ifdef __cplusplus
}
#endif

#endif /* ATLAS_H */
