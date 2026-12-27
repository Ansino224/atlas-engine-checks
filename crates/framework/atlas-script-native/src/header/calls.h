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

