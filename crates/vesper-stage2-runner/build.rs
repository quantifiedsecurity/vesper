//! Generates `vcl_host.rs` from `packages/vesper-cranelift/cranelift.vsys`:
//! one Wasmtime import per function of the `vesper:cranelift/vcl@0.1.0`
//! interface, over the `vesper-cranelift-sys` shim linked into the runner.
//!
//! The mapping is the one `crates/vesper-cranelift-component/build.rs`
//! documents for the component's exports (`tests/vcl_table.rs` checks the
//! two agree on the function list against the checked-in `vcl.wit`).

use std::fmt::Write as _;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Elem {
    U8,
    U32,
    U64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    U32,
    U64,
    I32,
    I64,
    Bool,
    Handle,
    Slice(Elem),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Value,
    In,
    Inout,
    Sink,
}

struct Param {
    name: String,
    mode: Mode,
    ty: Ty,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ret {
    Unit,
    Scalar(Ty),
    OptHandle,
}

struct Func {
    name: String,
    params: Vec<Param>,
    ret: Ret,
}

/// Wasmtime's `func_wrap` takes at most this many parameters.
const MAX_FLAT_PARAMS: usize = 16;
/// The interface's name in a core module's imports.
const VCL: &str = "vesper:cranelift/vcl@0.1.0";
const UNIT_RESULT: &str = "Unit";

fn scalar(t: &str) -> Option<Ty> {
    Some(match t {
        "u32" => Ty::U32,
        "u64" => Ty::U64,
        "i32" => Ty::I32,
        "i64" => Ty::I64,
        "bool" => Ty::Bool,
        _ => return None,
    })
}

fn ty(t: &str, handles: &[String]) -> Result<Ty, String> {
    if let Some(s) = scalar(t) {
        return Ok(s);
    }
    if handles.iter().any(|h| h == t) {
        return Ok(Ty::Handle);
    }
    if let Some(e) = t.strip_prefix("CSlice[").and_then(|r| r.strip_suffix(']')) {
        return Ok(Ty::Slice(match e {
            "u8" => Elem::U8,
            "u32" => Elem::U32,
            "u64" => Elem::U64,
            _ => return Err(format!("unsupported slice element `{e}`")),
        }));
    }
    Err(format!("unsupported type `{t}`"))
}

fn parse(src: &str) -> Result<Vec<Func>, String> {
    let handles: Vec<String> = src
        .lines()
        .filter_map(|l| {
            l.trim()
                .strip_prefix("linear extern type ")
                .and_then(|r| r.strip_suffix(';'))
                .map(str::to_string)
        })
        .collect();
    let mut out = Vec::new();
    for line in src.lines().map(str::trim) {
        let Some(rest) = line.strip_prefix("fn ") else {
            continue;
        };
        let err = |m: String| format!("{m} in `{line}`");
        let (name, rest) = rest.split_once('(').ok_or_else(|| err("no `(`".into()))?;
        let (params, rest) = rest.split_once(')').ok_or_else(|| err("no `)`".into()))?;
        let tail = rest.trim();
        let ret = if tail == ";" {
            Some(UNIT_RESULT)
        } else {
            tail.strip_prefix("->")
                .map(str::trim)
                .and_then(|r| r.strip_suffix(';'))
                .and_then(|r| r.strip_prefix("ForeignVal["))
                .and_then(|r| r.strip_suffix(']'))
        }
        .ok_or_else(|| err("result is not ForeignVal[..]".into()))?;
        let ret = if ret == UNIT_RESULT {
            Ret::Unit
        } else if ret.starts_with("Option[") {
            Ret::OptHandle
        } else {
            Ret::Scalar(scalar(ret).ok_or_else(|| err(format!("result `{ret}`")))?)
        };
        let mut ps = Vec::new();
        for p in params.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let p = p.strip_prefix("nocapture ").unwrap_or(p);
            let (mode, p) = if let Some(r) = p.strip_prefix("inout ") {
                (Mode::Inout, r)
            } else if let Some(r) = p.strip_prefix("in ") {
                (Mode::In, r)
            } else if let Some(r) = p.strip_prefix("sink ") {
                (Mode::Sink, r)
            } else {
                (Mode::Value, p)
            };
            let (pname, pty) = p
                .split_once(':')
                .ok_or_else(|| err(format!("parameter `{p}`")))?;
            ps.push(Param {
                name: pname.trim().to_string(),
                mode,
                ty: ty(pty.trim(), &handles).map_err(err)?,
            });
        }
        out.push(Func {
            name: name.trim().to_string(),
            params: ps,
            ret,
        });
    }
    Ok(out)
}

fn kebab(name: &str) -> String {
    name.replace('_', "-")
}

fn handed_back(p: &Param) -> Option<Elem> {
    match (p.mode, p.ty) {
        (Mode::Inout, Ty::Slice(e)) => Some(e),
        _ => None,
    }
}

/// A function the shim answers for no crossing when nothing is lent.
fn is_lend_call(f: &Func) -> bool {
    f.params
        .first()
        .is_some_and(|p| p.name == "call" && p.ty == Ty::U64 && p.mode == Mode::Value)
}

fn flat(t: Ty) -> &'static str {
    match t {
        Ty::U64 | Ty::I64 | Ty::Handle => "i64",
        _ => "i32",
    }
}

fn main() {
    if !cfg!(feature = "vcl-host") {
        return;
    }
    println!("cargo:rerun-if-env-changed=VESPER_CRANELIFT_VSYS");
    let vsys = match std::env::var_os("VESPER_CRANELIFT_VSYS") {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap())
            .join("../../packages/vesper-cranelift/cranelift.vsys"),
    };
    println!("cargo:rerun-if-changed={}", vsys.display());
    let src = std::fs::read_to_string(&vsys).expect("read cranelift.vsys");
    let funcs = parse(&src).expect("parse cranelift.vsys");
    let mut rs = String::new();
    writeln!(
        rs,
        "// Generated by build.rs from cranelift.vsys ({} functions).",
        funcs.len()
    )
    .unwrap();
    writeln!(rs, "const VCL: &str = \"{VCL}\";").unwrap();
    writeln!(rs, "/// The `vcl-*` function names, in `.vsys` order.").unwrap();
    writeln!(rs, "pub const VCL_FUNCTIONS: &[&str] = &[").unwrap();
    for f in &funcs {
        writeln!(rs, "    \"{}\",", kebab(&f.name)).unwrap();
    }
    writeln!(rs, "];").unwrap();
    writeln!(rs, "#[allow(unused_variables, unused_mut, clippy::identity_op)]\npub(crate) fn add_generated(l: &mut Linker<HostState>) -> wasmtime::Result<()> {{").unwrap();
    for f in &funcs {
        export(&mut rs, f);
    }
    writeln!(rs, "    Ok(())\n}}").unwrap();
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("vcl_host.rs"), rs).unwrap();
}

fn export(rs: &mut String, f: &Func) {
    let mem = f.params.iter().any(|p| handed_back(p).is_some());
    let mut core_params = vec!["mut c: Caller<'_, HostState>".to_string()];
    let mut prologue = String::new();
    let mut args = Vec::new();
    let mut epilogue = String::new();
    let mut back = Vec::new();
    for (i, p) in f.params.iter().enumerate() {
        let a = format!("a{i}");
        match p.ty {
            Ty::Slice(e) => {
                core_params.push(format!("{a}p: i32"));
                core_params.push(format!("{a}n: i32"));
                let inout = p.mode == Mode::Inout;
                match e {
                    // Bytes are used where they sit: the shim does not call
                    // back into the guest while it reads or writes them.
                    Elem::U8 => writeln!(
                        prologue,
                        "        let {a} = raw_bytes(&mut c, {a}p, {a}n)?;"
                    )
                    .unwrap(),
                    Elem::U64 => writeln!(
                        prologue,
                        "        let mut {a} = read_words(&mut c, {a}p, {a}n)?;"
                    )
                    .unwrap(),
                    // A `u32` slice crosses as 8-byte words.
                    Elem::U32 => writeln!(
                        prologue,
                        "        let mut {a}: Vec<u32> = read_words(&mut c, {a}p, {a}n)?.into_iter().map(|x| x as u32).collect();"
                    )
                    .unwrap(),
                }
                if e == Elem::U8 {
                    // In place: no copy in, nothing to write back.
                    args.push(format!("{a}.0, {a}.1"));
                    if inout {
                        back.push((a.clone(), format!("{a}p"), format!("{a}n")));
                    }
                } else if inout {
                    args.push(format!("{a}.as_mut_ptr(), {a}.len()"));
                    let write = match e {
                        Elem::U8 => unreachable!(),
                        Elem::U64 => format!("write_words(&mut c, {a}p, &{a})?;"),
                        Elem::U32 => format!(
                            "write_words(&mut c, {a}p, &{a}.iter().map(|&x| u64::from(x)).collect::<Vec<_>>())?;"
                        ),
                    };
                    writeln!(epilogue, "        {write}").unwrap();
                    back.push((a.clone(), format!("{a}p"), format!("{a}n")));
                } else {
                    args.push(format!("{a}.as_ptr(), {a}.len()"));
                }
            }
            Ty::Bool => {
                core_params.push(format!("{a}: i32"));
                args.push(format!("{a} != 0"));
            }
            Ty::Handle => {
                core_params.push(format!("{a}: i64"));
                args.push(format!("{a} as usize as _"));
            }
            t => {
                core_params.push(format!("{a}: {}", flat(t)));
                args.push(format!("{a} as _"));
            }
        }
    }
    if is_lend_call(f) {
        args[0] = "0".into();
    }
    if mem {
        core_params.push("ret: i32".into());
    }
    assert!(
        core_params.len() - 1 <= MAX_FLAT_PARAMS,
        "{}: too many parameters",
        f.name
    );
    let ret_ty = if mem {
        "()".to_string()
    } else {
        match f.ret {
            Ret::Unit => "()".into(),
            Ret::OptHandle => "i64".into(),
            Ret::Scalar(t) => flat(t).into(),
        }
    };
    let call = format!("vesper_cranelift_sys::{}({})", f.name, args.join(", "));
    writeln!(
        rs,
        "    l.func_wrap(VCL, \"{}\", |{}| -> wasmtime::Result<{ret_ty}> {{",
        kebab(&f.name),
        core_params.join(", ")
    )
    .unwrap();
    rs.push_str(&prologue);
    if f.ret == Ret::Unit {
        writeln!(rs, "        // SAFETY: the shim's contract over buffers read above.\n        unsafe {{ {call} }};").unwrap();
    } else {
        writeln!(
            rs,
            "        // SAFETY: as above.\n        let r = unsafe {{ {call} }};"
        )
        .unwrap();
    }
    rs.push_str(&epilogue);
    let conv = match f.ret {
        Ret::Unit => String::new(),
        Ret::OptHandle => "r as usize as i64".into(),
        Ret::Scalar(t) => format!("r as {}", flat(t)),
    };
    if !mem {
        if f.ret == Ret::Unit {
            writeln!(rs, "        Ok(())").unwrap();
        } else {
            writeln!(rs, "        Ok({conv})").unwrap();
        }
    } else {
        // Canonical ABI result area: the scalar (aligned to its size), then
        // each handed-back list as (pointer, length). The list is returned
        // where it came in: the result is written over the caller's buffer.
        writeln!(rs, "        let ret = ret as u32;").unwrap();
        let mut at = 0usize;
        match f.ret {
            Ret::Unit => {}
            Ret::OptHandle | Ret::Scalar(Ty::U64 | Ty::I64 | Ty::Handle) => {
                writeln!(rs, "        put_i64(&mut c, ret + {at}, {conv})?;").unwrap();
                at += 8;
            }
            Ret::Scalar(_) => {
                writeln!(rs, "        put_i32(&mut c, ret + {at}, {conv})?;").unwrap();
                at += 4;
            }
        }
        for (_, p, n) in &back {
            writeln!(rs, "        put_i32(&mut c, ret + {at}, {p})?;").unwrap();
            writeln!(rs, "        put_i32(&mut c, ret + {}, {n})?;", at + 4).unwrap();
            at += 8;
        }
        writeln!(rs, "        Ok(())").unwrap();
    }
    writeln!(rs, "    }})?;").unwrap();
}
