# JSON construction and assertions

Import `json`, `JsonNull`, `expect_json_exact`, and `expect_json_includes`
from `@vesper/serde::json`. Write a space between `json` and its opening
brace. The tag produces an owned `Value`. Object keys
are string expressions and values can be strings, booleans, u8, u32, u64,
i64, finite binary64 numbers,
`JsonNull {}`, or other JSON values. The array form is `json { [a, b] }`.

```vesper
let user = json {
    "name": name,
    "address": { "city": "Oslo" },
    "roles": ["reader", "writer"],
    "deleted": JsonNull {}
};
let expected = json { "address": { "city": "Oslo" } };
expect_json_includes(in user, in expected)
```

Construction checks the result with the bounded JSON parser and has the
`Fail[Error]` effect. Duplicate keys, including computed keys with the same
name, raise a parse error. To read a response use
`parse_json(in bytes, limits)`. To serialize, import the `JsonWrite` trait
and call `value.write_json(inout bytes)`.

Use `json { value }` for a scalar. Inside a JSON object or array, write
nested objects as `{ ... }` and arrays as `[ ... ]`. For a collection
with a runtime size, start with
`json_object()` or `json_array()`, append with `json_field` or `json_push`,
and call `finish_object` or `finish_array` with the desired parser limits.
The tag uses `json_limits()` and evaluates fields and elements in source order.
Builders can be nested directly and are validated together when the outer
container is finished, including checks for duplicate keys.
Object and array builders can also be added directly to other builders. The
outermost `finish_object` or `finish_array` validates the complete tree,
including duplicate keys in nested objects.

Exact equality compares every object field, independent of order. Includes
requires every expected field recursively and permits extra actual fields.
Both compare arrays by position and length, distinguish absent fields from
null, and compare decoded Unicode strings. Numbers retain their original
decimal spelling, so large integers remain distinct and `1` differs from
`1.0`. The assertion helpers return a boolean following Vesper test conventions.
Object matching scans actual keys for each expected key, so an object with
`a` actual fields and `e` expected fields takes up to `a * e` key comparisons,
in addition to comparisons of matching values. String comparison scans the
decoded contents. The comparison helpers do not meter work independently;
bound untrusted input and token counts through `Limits` before parsing.

The JSON test policy checks newly added valid object and array literals in
Vesper tests and fixture programs under `tests/fixtures`. It flags redundant
`json` tags on nested field values and array elements. It also checks
scalars and fragments when their context identifies them as JSON. When a test
needs literal bytes, add a same-line comment such as
`// json-literal-allow: checks canonical encoding`. The formatter may move it
to the following line. A reason is required.
