//! Host-default objects under Wasm (#6560): a module with an empty triple,
//! built by Stage 2 through the Cranelift component, is the native shim's
//! object byte for byte when the embedder passes the host's ISA settings
//! (`cranelift_native`'s ISA), and the triple's baseline object when it
//! passes none.
mod support;

use support::*;
use vesper_cranelift_sys::codes::{atomic_rmw, linkage, memflag, unary};
use vesper_cranelift_sys::host_isa::detected_host;
use vesper_cranelift_sys::*;

/// The shim's `i64` and `f64` type codes (`codes::TYPE_LANES`).
const I64: u32 = 4;
const F64: u32 = 7;
/// tests/fixtures/host_isa.ves's module: its name and flags.
const MODULE_NAME: &str = "host_isa";
const MODULE_FLAGS: &str = "opt_level=speed";
/// The fixture's entry and the functions it defines.
const ENTRY: &str = "host_isa_object";
const FLOOR: &str = "host_floor";
const FETCH_ADD: &str = "host_fetch_add";
/// The default calling convention's code.
const CALL_CONV_DEFAULT: u32 = 0;

/// Declares `name` with `params` and one `ret`, and a builder whose entry
/// block takes the parameters; returns the function, the builder and the
/// parameters.
///
/// # Safety
/// `m` is a live module.
unsafe fn start(
    m: *mut Module,
    name: &str,
    params: &[u32],
    ret: u32,
) -> (u32, *mut Builder, Vec<u32>) {
    // SAFETY: `m` is live; each handle comes from the call before it.
    unsafe {
        let sig = vcl_sig_new(m, CALL_CONV_DEFAULT);
        for &p in params {
            vcl_sig_param(m, sig, p);
        }
        vcl_sig_return(m, sig, ret);
        let func = vcl_declare_function(m, name.as_ptr(), name.len(), linkage::EXPORT, sig);
        let b = vcl_builder_new(m, sig);
        let entry = vcl_create_block(b);
        let values = params
            .iter()
            .map(|&p| vcl_append_block_param(b, entry, p))
            .collect();
        vcl_switch_to_block(b, entry);
        (func, b, values)
    }
}

/// Returns `v`, then finalizes and defines the builder as `func`.
///
/// # Safety
/// `m` and `b` are live; `b` is consumed.
unsafe fn finish(m: *mut Module, func: u32, b: *mut Builder, v: u32) {
    // SAFETY: live handles; `b` is defined once.
    unsafe {
        vcl_return(b, &v, 1);
        vcl_seal_all_blocks(b);
        assert_eq!(vcl_builder_finalize(b), 0, "finalize");
        assert_eq!(vcl_define_function(m, func, b), 0, "define");
    }
}

/// The fixture's object built natively for `triple` (empty: the host, as
/// `cranelift_native` detects it).
fn native_object(triple: &str) -> Vec<u8> {
    // SAFETY: every pointer is a live buffer of the given length; each
    // handle is consumed once.
    unsafe {
        let m = vcl_module_new(
            triple.as_ptr(),
            triple.len(),
            MODULE_FLAGS.as_ptr(),
            MODULE_FLAGS.len(),
            MODULE_NAME.as_ptr(),
            MODULE_NAME.len(),
        );
        assert!(!m.is_null(), "module for {triple:?}");
        let (func, b, x) = start(m, FLOOR, &[F64], F64);
        let y = vcl_unary(b, unary::FLOOR, x[0]);
        finish(m, func, b, y);
        let (func, b, p) = start(m, FETCH_ADD, &[I64, I64], I64);
        let trusted = memflag::NOTRAP | memflag::ALIGNED;
        let old = vcl_atomic_rmw(b, atomic_rmw::ADD, I64, trusted, p[0], p[1]);
        finish(m, func, b, old);
        let o = vcl_module_finish(m);
        assert!(!o.is_null(), "finish");
        let mut bytes = vec![0u8; vcl_object_len(o) as usize];
        vcl_object_read(o, 0, bytes.as_mut_ptr(), bytes.len());
        vcl_object_free(o);
        bytes
    }
}

#[test]
fn host_default_objects_match_the_native_isa() {
    let Some(stage2) = stage2::stage2() else {
        return;
    };
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let host = detected_host().unwrap();
    let component = stage2
        .build(&format!(
            "{}\n{}",
            fixture("host_isa.ves"),
            stage2::entry_main(ENTRY)
        ))
        .unwrap_or_else(|e| panic!("Stage 2 refused the fixture:\n{e}"));
    let object = |settings| {
        let id = stage2.run_with_settings(&component, settings).unwrap();
        assert_ne!(id, 0, "the fixture failed (settings {settings:?})");
        stage2.published(id).expect("published")
    };
    let detected = object(&host.settings);
    let baseline = object("");
    assert!(
        detected == native_object(""),
        "with {:?}, the component's host object is not cranelift_native's",
        host.settings
    );
    assert!(
        baseline == native_object(&host.triple),
        "with no settings, the component's host object is not {}'s baseline",
        host.triple
    );
    eprintln!(
        "{}: settings {:?}; the host object {} the baseline one",
        host.triple,
        host.settings,
        if detected == baseline {
            "is"
        } else {
            "differs from"
        }
    );
}
