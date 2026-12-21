//! Compile the Vesper libraries `flux`, `flux_sasl`, `flux_tls` and `flux_channel` (the Loom
//! packages in vesper/) into static libraries and check the committed binding (see
//! docs/maintenance/porting-a-crate.md).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    {
        let port = vesper_port_harness::Port::new("flux", "vesper").binding("port/binding.rs");
        // The divergence check: one deliberate change per ported kernel,
        // which the tests must catch (CI asserts that they fail). One at a
        // time with `VESPER_FLUX_DIVERGE=<kernel>`, or all.
        #[cfg(feature = "vesper-port-divergent")]
        let port = {
            println!("cargo:rerun-if-env-changed=VESPER_FLUX_DIVERGE");
            let only = std::env::var("VESPER_FLUX_DIVERGE").ok();
            DIVERGENT
                .iter()
                .filter(|(kernel, _, _)| only.as_deref().is_none_or(|k| k == *kernel))
                .fold(port, |port, (_, from, to)| port.edit(from, to))
        };
        port.build();
    }
    // The Kafka client's security layers are libraries of their own, so the
    // main library stays small: SASL and stream TLS 1.3 over the crypto kernels.
    vesper_port_harness::Port::new("flux_sasl", "vesper/sasl")
        .binding("port/sasl_binding.rs")
        .build();
    vesper_port_harness::Port::new("flux_tls", "vesper/tls")
        .binding("port/tls_binding.rs")
        .build();
    // The Kafka channel: sockets, TLS, SASL, framing and the cluster client.
    // Linux keeps Pulse's epoll driver inside the channel, so its binding
    // differs from the one macOS and Windows share (`poll` and `WSAPoll`).
    let binding = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("macos" | "windows") => "port/channel_binding_poll.rs",
        _ => "port/channel_binding.rs",
    };
    vesper_port_harness::Port::new("flux_channel", "vesper/channel")
        .binding(binding)
        .build();
}

/// The divergence edits (mirrored in BUILD.bazel): each kernel's name, the
/// text it replaces and the wrong text (in whichever package file holds it).
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT: &[(&str, &str, &str)] = &[
    // union: the second set's weights are dropped.
    (
        "union",
        "            acc = acc_add(acc, cell(in b, wrapping_add(bj, width)));\n",
        "            acc = acc_add(acc, 0);\n",
    ),
    // filter: `AtLeast` becomes strictly greater.
    (
        "filter",
        "                key >= value\n",
        "                key > value\n",
    ),
    // consolidate: zero sums are kept.
    (
        "consolidate",
        "        if !acc_is_zero(acc) {\n            if !acc_fits(acc) {\n                overflow = true;\n            }\n            push_row(inout r#out, in cells, fat, width);",
        "        if true {\n            if !acc_fits(acc) {\n                overflow = true;\n            }\n            push_row(inout r#out, in cells, fat, width);",
    ),
    // join: the join product limit is off by one.
    (
        "join",
        "    if product > max_product {\n",
        "    if product >= max_product {\n",
    ),
    // frontier: an empty table publishes 0 instead of keeping its bound.
    (
        "frontier",
        "    let mut min = watermark;\n",
        "    let mut min: i64 = 0;\n",
    ),
    // accumulator (vesper/src/acc.ves): one row more than `max_rows` fits.
    (
        "accumulator",
        "    if count >= a.max_rows {\n",
        "    if count > a.max_rows {\n",
    ),
    // cdc (vesper/src/cdc.ves): flags 1 is accepted.
    (
        "cdc",
        "        if flags != 0 {\n",
        "        if flags > 1 {\n",
    ),
    // log (vesper/src/log.ves): the header says version 2.
    (
        "log",
        "    put_u16(inout h, 1);\n",
        "    put_u16(inout h, 2);\n",
    ),
    // image (vesper/src/image.ves): a node's row count is not checked
    // against the circuit's row limit.
    (
        "image",
        "        if width != get(in widths, i) || count > max_rows {\n",
        "        if width != get(in widths, i) {\n",
    ),
    // spine (vesper/src/spine.ves): a manifest batch of 0 rows is accepted.
    (
        "spine",
        "            if n == 0 || n > max_rows {\n",
        "            if n > max_rows {\n",
    ),
    // kafka_wire (vesper/records/src/kafka_wire.ves): decoded record keys are dropped.
    (
        "kafka_wire",
        "        si64(inout out_rec, rb +% 3, klen_i);\n",
        "        si64(inout out_rec, rb +% 3, -1);\n",
    ),
    // kafka_encode (vesper/records/src/kafka_wire.ves): timestamp deltas wrap
    // instead of saturating.
    (
        "kafka_encode",
        "        let ts_delta = sat_sub_i64(meta[m], base_ts);\n",
        "        let ts_delta = wrapping_sub(meta[m], base_ts);\n",
    ),
    // kafka_api responses (vesper/wire/src/kafka_api.ves): strings are not
    // checked to be UTF-8.
    (
        "kafka_api",
        "    if !utf8_ok(in b, start, at) {\n",
        "    if false {\n",
    ),
    // kafka_api requests: a string's i16 length may overflow.
    (
        "kafka_request",
        "        if n > I16_MAX {\n",
        "        if n > I32_MAX {\n",
    ),
    // circuit (vesper/src/circuit.ves): a planned join is keyed by its
    // right column.
    (
        "circuit",
        "                width,\n                wrapping_add(ka, 1),\n",
        "                width,\n                wrapping_add(kb, 1),\n",
    ),
];
