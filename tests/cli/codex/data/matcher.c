// Native Node-API observer for the published offline matcher. It loads the
// page's own JS bytes unchanged. Test expectations stay in the Vesper caller.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

// The stable Node-API ABI is available from the host executable even in a
// runtime installation without the optional development headers.
typedef struct napi_env__ *Env;
typedef struct napi_value__ *Value;
typedef int Status;
enum { OK = 0, HOST_ERROR = 2, INPUT_LIMIT = 1024 * 1024 };
extern Status napi_get_global(Env, Value *);
extern Status napi_get_named_property(Env, Value, const char *, Value *);
extern Status napi_create_string_utf8(Env, const char *, size_t, Value *);
extern Status napi_get_value_string_utf8(Env, Value, char *, size_t, size_t *);
extern Status napi_run_script(Env, Value, Value *);
extern Status napi_call_function(Env, Value, Value, size_t, const Value *, Value *);
extern Status napi_get_array_length(Env, Value, uint32_t *);
extern Status napi_get_element(Env, Value, uint32_t, Value *);
extern Status napi_create_array_with_length(Env, size_t, Value *);
extern Status napi_set_element(Env, Value, uint32_t, Value);
extern Status napi_get_null(Env, Value *);
extern Status napi_get_and_clear_last_exception(Env, Value *);

static void check(Status status) {
    if (status != OK) {
        fprintf(stderr, "Node-API status %d\n", status);
        exit(HOST_ERROR);
    }
}

static Value property(Env env, Value owner, const char *name) {
    Value value;
    check(napi_get_named_property(env, owner, name, &value));
    return value;
}

static Value input(Env env, const char *path) {
    static char bytes[INPUT_LIMIT];
    FILE *file = fopen(path, "rb");
    if (!file) exit(HOST_ERROR);
    size_t length = fread(bytes, 1, sizeof(bytes), file);
    if (length == sizeof(bytes) || ferror(file) || fclose(file)) exit(HOST_ERROR);
    Value text;
    check(napi_create_string_utf8(env, bytes, length, &text));
    return text;
}

static Value json_call(Env env, Value json, const char *op, Value input) {
    Value result;
    check(napi_call_function(env, json, property(env, json, op), 1, &input, &result));
    return result;
}

Value napi_register_module_v1(Env env, Value exports) {
    Value global, ignored;
    check(napi_get_global(env, &global));
    check(napi_run_script(env, input(env, "search.js"), &ignored));
    Value parse = property(env, global, "parseQuery");
    Value search = property(env, global, "search");
    Value json = property(env, global, "JSON");
    Value index = json_call(env, json, "parse", input(env, "site/search-index.json"));
    Value queries = json_call(env, json, "parse", input(env, "queries.json"));
    Value answers;
    uint32_t count;
    check(napi_get_array_length(env, queries, &count));
    check(napi_create_array_with_length(env, count, &answers));
    for (uint32_t i = 0; i < count; ++i) {
        Value raw, query, hits;
        check(napi_get_element(env, queries, i, &raw));
        if (napi_call_function(env, global, parse, 1, &raw, &query) == OK) {
            Value args[] = {query, index};
            check(napi_call_function(env, global, search, 2, args, &hits));
        } else {
            check(napi_get_and_clear_last_exception(env, &ignored));
            check(napi_get_null(env, &hits));
        }
        check(napi_set_element(env, answers, i, hits));
    }
    Value result = json_call(env, json, "stringify", answers);
    size_t length;
    check(napi_get_value_string_utf8(env, result, NULL, 0, &length));
    char *bytes = malloc(length + 1);
    if (!bytes) exit(HOST_ERROR);
    check(napi_get_value_string_utf8(env, result, bytes, length + 1, &length));
    if (fwrite(bytes, 1, length, stdout) != length) exit(HOST_ERROR);
    free(bytes);
    return exports;
}
