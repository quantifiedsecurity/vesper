//! Under `vesper-port`, compile the Vesper port into a static library and
//! check the committed binding (see docs/maintenance/porting-a-crate.md).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "vesper-port")]
    {
        let port = vesper_port_harness::Port::new("umem", "../../packages/vesper-warp-umem")
            .binding("port/binding.rs")
            .rust_types("crate");
        #[cfg(feature = "vesper-port-divergent")]
        let port = DIVERGENT_EDITS
            .iter()
            .fold(port, |port, (from, to)| port.edit(from, to));
        port.build();
    }
}

/// One deliberate bug per ported module. Each
/// must make its module's tests fail.
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT_EDITS: &[(&str, &str)] = &[
    // ring: a reservation may take one slot too many.
    (
        "        if n == 0 || self.free_entries(n) < n {",
        "        if n == 0 || wrapping_add(self.free_entries(n), 1) < n {",
    ),
    // soft: loopback no longer delivers.
    (
        "            if valid && n.mode == SoftNicMode::Loopback {",
        "            if valid && n.mode == SoftNicMode::Scripted {",
    ),
    // driver: a zero-length rx descriptor is accepted.
    (
        "        if d.len == 0 {",
        "        if d.len == 4294967295 {",
    ),
];
