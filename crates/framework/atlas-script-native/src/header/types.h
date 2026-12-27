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

