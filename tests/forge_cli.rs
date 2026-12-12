//! Real source parser/typed-host/resolved-lowering/checker/authority CLI pipeline.
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
fn binary() -> PathBuf {
    let path = std::env::var_os("VESPER_SOURCE_MACROS_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_vesper")));
    let exe = PathBuf::from(format!("{}.exe", path.display()));
    if exe.is_file() { exe } else { path }
}
fn output(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .by_ref()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr
            .by_ref()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(45) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("source macro CLI timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = reader.join().unwrap();
    let stderr = errors.join().unwrap();
    assert!(stdout.len() <= 2 * 1024 * 1024 && stderr.len() <= 2 * 1024 * 1024);
    Output {
        status,
        stdout,
        stderr,
    }
}
struct Fixture {
    dir: PathBuf,
    path: PathBuf,
}
impl Fixture {
    fn new(source: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-source-macros-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("original.ves");
        fs::write(&path, source.as_bytes()).unwrap();
        Self { dir, path }
    }
}
#[test]
fn imported_catalog_preserves_pulse_loans_protocol_states_and_register_counts() {
    const REGISTER: &str = r#"use @vesper-std/core::silicon::modify_reg;
copy struct Word { value: u64 }
struct Register { word: Word, reads:u64, writes:u64 }
struct Device { r:Register }
fn value(inout calls:u64) -> u64 {calls=wrapping_add(calls,1);42}
impl Register {
    fn read_for_update(inout self) -> Word { self.reads=wrapping_add(self.reads,1); self.word }
    fn write(inout self, word: Word) { self.writes=wrapping_add(self.writes,1); self.word = word; }
}
impl Word {
    fn set(self, value: u64) -> Word { Word { value } }
}
pub fn main() -> u64 {
    let mut dev = Device { r:Register { word:Word { value:0 }, reads:0, writes:0 } };
    let mut calls=0u64;
    modify_reg inout dev.r { .set = value(inout calls) };
    if calls==1 && dev.r.reads==1 && dev.r.writes==1 { dev.r.word.value } else { 0 }
}
"#;
    const CHANNEL: &str = r#"use @vesper-std/core::chorus::{send, recv, close};
linear struct Request {}
linear struct Awaiting { value: u64 }
linear struct Done {}
impl Request {
    fn send(sink self, value: u64) -> Awaiting {
        let Request {} = self;
        Awaiting { value }
    }
}
impl Awaiting {
    fn recv(sink self) -> (u64, Done) {
        let Awaiting { value } = self;
        (value, Done {})
    }
}
impl Done {
    fn close(sink self) { let Done {} = self; }
}
pub fn main() -> u64 {
    let ch = Request {};
    send 42 on sink ch;
    recv n from sink ch;
    close sink ch;
    n
}
"#;
    const HANDSHAKE: &str = r#"use @vesper-std/core::pulse::{par};
fn meet(in mine:Atomic[u64],in other:Atomic[u64])->u64 {
    mine.store(21,MemoryOrder::Release);
    let mut spins=10000000u64;
    while spins>0 && other.load(MemoryOrder::Acquire)==0 {spins=wrapping_sub(spins,1);};
    other.load(MemoryOrder::Acquire)
}
pub fn main()->u64{
    let a:Atomic[u64]=Atomic::new(0);let b:Atomic[u64]=Atomic::new(0);
    let (x,y)=par {meet(in a,in b)} and {meet(in b,in a)};
    wrapping_add(x,y)
}"#;
    const EFFECT_HANDSHAKE: &str = r#"use @vesper-std/core::pulse::{par};
linear effect Read {fn answer()->u64;}
fn meet(in mine:Atomic[u64],in other:Atomic[u64])->u64 eff [Read] {
    mine.store(Read::answer(),MemoryOrder::Release);
    let mut spins=10000000u64;
    while spins>0 && other.load(MemoryOrder::Acquire)==0 {spins=wrapping_sub(spins,1);};
    other.load(MemoryOrder::Acquire)
}
pub fn main()->u64{
    let a:Atomic[u64]=Atomic::new(0);let b:Atomic[u64]=Atomic::new(0);
    let half=21u64;
    handle Read in {
    let (x,y)=par {meet(in a,in b)} and {meet(in b,in a)};
    wrapping_add(x,y)
    } with {return value=>value,answer(resume)=>resume(half),}
}"#;
    let fixture = Fixture::new(HANDSHAKE);
    let package = fixture.dir.join("program");
    fs::create_dir_all(package.join("src")).unwrap();
    let module = package.join("src/main.ves");
    let core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packages/vesper-std/core");
    fs::write(package.join("Loom.toml"), format!(
        "[package]\nname = \"@local/pulse-test\"\nversion = \"0.1.0\"\nedition = \"2026\"\nlicense = \"MIT OR Apache-2.0\"\ncapability_ceiling = [\"Fail\", \"Alloc\"]\n[dependencies]\n\"@vesper-std/core\" = {{ version = \"^0.1\", path = {:?} }}\n",core.canonicalize().unwrap().display().to_string()
    )).unwrap();
    let run = |source: &str, command: &str, workers: &str| {
        fs::write(&module, source).unwrap();
        output(
            Command::new(binary())
                .env("VESPER_WORKERS", workers)
                .arg(command)
                .arg(&package),
        )
    };
    // On the serial control schedule only one child observes its peer's
    // store. With overlap both must observe it before the bounded wait ends.
    for (workers, expected) in [("1", "21\n"), ("2", "42\n")] {
        for source in [HANDSHAKE, EFFECT_HANDSHAKE] {
            let result = run(source, "jit", workers);
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(
                result.stdout,
                expected.as_bytes(),
                "{source}, workers={workers}"
            );
        }
    }
    let branch = CHANNEL.replace(
        "close sink ch;",
        "if n==42 {close sink ch;} else {close sink ch;};",
    );
    for source in [
        r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
fn after_checkpoint() -> u64 eff [Fail[u64]] {
    Fail::raise(99u64);
    0u64
}
fn nested(outer: u64, middle: u64, inner: u64) -> u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within outer.ms() {
                within middle.ms() {
                    within inner.ms() {
                        Cancel::check();
                        after_checkpoint()
                    } on_timeout { 3u64 }
                } on_timeout { 7u64 }
            } on_timeout { 42u64 }
        } with {
            return (v, tick) => v,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    } with { return v => v, raise(e, _) => e, }
}
fn two() -> u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within 20.ms() { within 1.ms() {Cancel::check();after_checkpoint()} on_timeout { 7u64 } } on_timeout { 42u64 }
        } with {return (v, tick) => v, now(tick, resume) => resume(tick, wrapping_add(tick, 1)),}
    } with { return v => v, raise(e, _) => e, }
}
pub fn main() -> u64 {
    if two() == 7 && nested(20, 2, 20) == 7 && nested(3, 2, 1) == 42 && nested(20, 20, 1) == 3
        && nested(20, 0, 20) == 7 && nested(0, 20, 20) == 42 && nested(20, 20, 20) == 99
    { 42 } else { 0 }
}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in pivot:u64) {let mid=pivot;let (_,_) = par {put(out s[0..mid],19)} and {put(out s[mid..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{within,par,Clock,Cancel};
fn forbidden(in n:u64)->u64 eff [Fail[u64]] {Fail::raise(n)}
pub fn main()->u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within 1.ms() {
                let (a,b) = par {Cancel::check(); forbidden(98u64)} and {forbidden(99u64)};
                wrapping_add(a,b)
            } on_timeout { wrapping_add(Clock::now(), 40) }
        } with {
            return (v,tick) => if tick == 3 {v} else {0},
            now(tick,resume) => resume(tick, wrapping_add(tick,1)),
        }
    } with {return v => v, raise(e,_) => e,}
}"#,
        r#"copy struct Pair { left: u64, right:u64 }
fn put(out dst:u64, in v:u64) { dst=v; }
pub fn main()->u64 {let mut p:Pair=uninit;p.right=42;put(out p.left, in p.right); p.left}"#,
        r#"fn f(out x:u64){x=42;} pub fn main()->u64{let mut s:u64;f(out s);s}"#,
        REGISTER,
        &branch,
        r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
let (_,_) = par {bump(inout a)} and {bump(inout b)};
wrapping_add(a,b)}"#,
        r#"use @vesper-std/core::pulse::{par};
fn bump(out x:u64){x=21;}
pub fn main()->u64{let mut a:u64=uninit;let mut b:u64=uninit;
let (_,_) = par {bump(out a)} and {bump(out b)};
wrapping_add(a,b)}"#,
        r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
if true { let (_,_) = par {bump(inout a)} and {bump(inout b)}; }
wrapping_add(a,b)}"#,
        r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
let (_,_) = par {a=19;} and {b=23;};
wrapping_add(a,b)}"#,
        r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
linear effect Trace { fn trace() -> u64; }
pub fn main() -> u64 {
    handle Trace in {
        handle Clock state tick = 0 in {
            within 3.ms() { Cancel::check(); Trace::trace() } on_timeout { 0u64 }
        } with {
            return (v, tick) => v,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    } with { return v => v, trace(resume) => resume(42), }
}"#,
        r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
pub fn main() -> u64 {
    handle Fail[u64] in {
        handle Clock state tick = 0 in {
            within 3.ms() { Cancel::check(); Fail::raise(42u64); 0u64 } on_timeout { 0u64 }
        } with {
            return (v, tick) => v,
            now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
        }
    } with { return v => v, raise(e, _) => e, }
}"#,
        r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { within 10.ms() {Cancel::check(); 0u64} on_timeout {7u64} } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
        r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { let (a,b)=par { Cancel::check(); 0u64 } and { Cancel::check(); 0u64 }; wrapping_add(a,b) } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
        r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { let (a,b)=par { Cancel::check(); 0u64 } and { 0u64 }; wrapping_add(a,b) } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
        r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 1.ms() { let (a,b)=par { 0u64 } and { Cancel::check(); 0u64 }; wrapping_add(a,b) } on_timeout { wrapping_add(left, right) }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
        r#"use @vesper-std/core::pulse::{par, within, Clock, Cancel};
pub fn main() -> u64 {
    let (left, right) = par { 19u64 } and { 23u64 };
    handle Clock state tick = 0 in {
        within 10.ms() { let (a,b)=par { Cancel::check(); 21u64 } and { Cancel::check(); 21u64 }; wrapping_add(a,b) } on_timeout { 0u64 }
    } with {
        return (v, tick) => v,
        now(tick, resume) => resume(tick, wrapping_add(tick, 1)),
    }
}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(inout s[0..1],19)} and {put(inout s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..1],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in x:u64, in y:u64) {
    if x == y {
        let (_,_) = par {put(out s[0..x],19)} and {put(out s[y..s.len()],23)};
    } else {s.fill(0);}
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
fn split(inout s:Slice[u64], in x:u64, in y:u64) {
    if x <= y {
        let (_,_) = par {put(inout s[0..x],19)} and {put(inout s[y..2],23)};
    }
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(inout s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in mid:u64) {let (_,_) = par {put(out s[0..mid],19)} and {put(out s[mid..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
pub fn main()->u64{let z:u64=21; let (x,y) = par {wrapping_add(z,1)} and {(true,z)}; let (yes,n)=y; if yes {wrapping_add(x,wrapping_sub(n,1))}else{0}}"#,
        r#"use @vesper-std/core::pulse::{par};
linear struct Packet{a:u64} pub fn main()->u64{let (x,y)=par {Packet{a:19}} and {23u64};let Packet{a}=x;wrapping_add(a,y)}"#,
        r#"use @vesper-std/core::pulse::{par};
struct Pair{a:u64,b:u64} fn read(in p:Pair)->u64{p.a} pub fn main()->u64{let p=Pair{a:19,b:23}; let (x,y) = par {read(in p)} and {p.b}; wrapping_add(x,y)}"#,
        r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn bump(inout p:u64){p=wrapping_add(p,1);}pub fn main()->u64{let mut p=Pair{a:18,b:22};let (_,_) = par {bump(inout p.a)} and {bump(inout p.b)}; wrapping_add(p.a,p.b)}"#,
        r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn put(out x:u64, n:u64){x=n;} pub fn main()->u64 {let mut p:Pair=uninit;let (_,_) = par {put(out p.a,19)} and {put(out p.b,23)}; wrapping_add(p.a,p.b)}"#,
    ] {
        for command in ["run", "jit"] {
            let result = run(source, command, "2");
            assert!(
                result.status.success(),
                "{source}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(result.stdout, b"42\n", "{source}");
        }
    }
    for source in [
        r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn bump(inout p:u64){p=wrapping_add(p,1);}pub fn main()->u64{let mut p=Pair{a:18,b:22};let (_,_) = par {bump(inout p.a)} and {bump(inout p.a)}; wrapping_add(p.a,p.b)}"#,
        r#"use @vesper-std/core::pulse::{par};
copy struct Pair{a:u64,b:u64} fn bump(inout p:u64){p=wrapping_add(p,1);}pub fn main()->u64{let mut p=Pair{a:18,b:22};let (_,_) = par {bump(inout p.a)} and {p.a}; wrapping_add(p.a,p.b)}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
fn split(inout s:Slice[u64], in x:u64, in y:u64) {
    if x >= y {
        let (_,_) = par {put(inout s[0..x],19)} and {put(inout s[y..2],23)};
    }
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(inout s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
fn split(inout s:Slice[u64], in x:u64, in y:u64) {
    if x == y {
        let (_,_) = par {put(inout s[0..x],19)} and {let y=0u64;put(inout s[y..2],23)};
    }
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(inout s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(inout p:Slice[u64], n:u64){p.try_set(0,n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(inout s[0..2],19)} and {put(inout s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
        r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..2],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#,
    ] {
        let result = run(source, "check", "2");
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("E0301"),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for (source,code) in [
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in x:u64, in y:u64) {
    if x <= y {
        let (_,_) = par {put(out s[0..x],19)} and {put(out s[y..s.len()],23)};
    } else {s.fill(0);}
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in x:u64, in y:u64) {
    if x != y {
        let (_,_) = par {put(out s[0..x],19)} and {put(out s[y..s.len()],23)};
    } else {s.fill(0);}
}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1,1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in mid:u64) {let (_,_) = par {put(out s[0..mid],19)} and {put(out s[2..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in mid:u64) {let (_,_) = par {put(out s[0..mid],19)} and {()};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.try_set(0,n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..1],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);p.fill(n);}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
let (_,_) = par {put(out s[0..1],19)} and {put(out s[1..2],23)};
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{Clock,Cancel,Pulse};
sugar hidden:expr emits eff [Clock] {
    rule(hidden $body:block)=>{Pulse::timed(|| {
        handle Cancel in { let v=$body; Cancel::check(); v }
        with {return v=>v, check(resume)=>resume(()),}
    })}
}
pub fn main()->u64{handle Clock state tick=0 in {
hidden {42u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}}"#.to_owned(),"E0144"),
        (r#"use @vesper-std/core::pulse::{par};
fn put(out p:Slice[u64], n:u64){p.fill(n);}
fn split(out s:Slice[u64], in pivot:u64) {let mut mid=pivot;let (_,_) = par {put(out s[0..mid],19)} and {put(out s[mid..s.len()],23)};}
pub fn main()->u64 {let mut s=ChunkSeq::new[u64]();s.push(0);s.push(0);
split(out s[0..2],1);
wrapping_add(s.try_get(0).unwrap_or(0),s.try_get(1).unwrap_or(0))}"#.to_owned(),"E1595"),
        (r#"copy struct Pair { left: u64, right:u64 }
fn put(out dst:u64, in v:u64) { dst=v; }
pub fn main()->u64 {let mut p:Pair=uninit;put(out p.left, in p.right);p.right=42; p.left}"#.to_owned(),"E1595"),
        (r#"fn f(out x:u64){x=42;} pub fn main()->u64{let mut s:u64=2;f(out s);s}"#.to_owned(),"E1595"),
        (r#"use @vesper-std/core::pulse::{within,Clock,Cancel};
linear effect Trace {fn trace()->u64;}
pub fn main()->u64{handle Clock state tick=0 in {
within 3.ms(){Cancel::check();Trace::trace()} on_timeout {0u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}}"#.to_owned(),"E0401"),
        (r#"use @vesper-std/core::pulse::{Clock,Cancel,Pulse};
sugar hidden:expr {rule(hidden $body:block)=>{match Pulse::timeout(3u64,|| $body){Result::Ok(v)=>v,Result::Err(_)=>0u64,}}}
pub fn main()->u64{handle Clock state tick=0 in {
hidden {Cancel::check();42u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}}"#.to_owned(),"E0144"),
        (r#"use @vesper-std/core::pulse::{Clock,Cancel,Pulse};
linear effect Trace {fn trace()->u64;}
sugar hidden:expr emits eff [Clock] {rule(hidden $body:block)=>{match Pulse::timeout(3u64,|| {let _=$body; Trace::trace()}){Result::Ok(v)=>v,Result::Err(_)=>0u64,}}}
pub fn main()->u64{handle Trace in {handle Clock state tick=0 in {
hidden {Cancel::check();42u64}
} with {return (v,tick)=>v, now(tick,resume)=>resume(tick,wrapping_add(tick,1)),}} with {return v=>v, trace(resume)=>resume(42),}}"#.to_owned(),"E0144"),
        (r#"use @vesper-std/core::pulse::{within, Clock, Cancel};
pub fn main()->u64 {within 3.ms(){Cancel::check();42u64} on_timeout {0u64}}"#.to_owned(),"E0401"),
        (r#"use @vesper-std/core::pulse::{par, Cancel};
pub fn main()->u64 {let (x,y)=par {Cancel::check();19u64} and {23u64};wrapping_add(x,y)}"#.to_owned(),"E0401"),
        (r#"use @vesper-std/core::pulse::{par,Cancel};
linear struct Token {v:u64}
fn token()->Token { Token{v:19} }
fn go()->u64 eff [Cancel] {
    let (a,b)=par {token()} and {Cancel::check();23u64};
    let Token{v}=a;
    wrapping_add(v,b)
}
pub fn main()->u64 {handle Cancel in {go()} with {return x=>x,check(k)=>0u64,}}"#.to_owned(),"E0402"),
        (r#"use @vesper-std/core::pulse::{par};
fn bump(inout x:u64){x=wrapping_add(x,1);}
pub fn main()->u64{let mut a=18u64;let mut b=22u64;
let (_,_) = par {bump(inout a)} and {bump(inout a)};
wrapping_add(a,b)}"#.to_owned(),"E0301"),
        (CHANNEL.replace("close sink ch;", "if n==42 {return n;} close sink ch;"),"E0302"),
        (CHANNEL.replace("close sink ch;", "close sink ch; close sink ch;"),"E0303"),
        (CHANNEL.replace("recv n from sink ch;", "send 1 on sink ch; recv n from sink ch;"),"E0202"),
        (REGISTER.replace("read_for_update", "read").replace("fn write(", "fn write_one_to_clear("),"E0202"),
        (REGISTER.replace("inout dev.r","inout dev.r[0]"),"E0141"),
    ] {
        let result=run(&source,"check","2");
        let diagnostics=String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success() && diagnostics.contains(code),"{source}: {diagnostics}");
    }
}

// Bazel provides the shipped tool on PATH. A clean Cargo build has only
// the compiler. Build the same verifier in the fixture in that case.
fn proof_commands(fixture: &Fixture) -> impl Fn() -> Command {
    let compiler = binary();
    let name = vesper::tool_commands::binary_name("proof");
    let local = compiler.with_file_name(&name);
    let mut paths = Vec::new();
    if let Some(tool) = vesper::tool_commands::locate("proof") {
        paths.push(tool.parent().unwrap().to_owned());
    } else if !local.is_file() {
        let tool = fixture.dir.join(name);
        let builder = std::env::var_os("VESPER_PORT_COMPILER")
            .map(PathBuf::from)
            .unwrap_or_else(|| compiler.clone());
        let status = Command::new(builder)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args(["build", "packages/vesper-tool-proof", "-o"])
            .arg(tool)
            .status()
            .unwrap();
        assert!(status.success(), "building the catalog verifier: {status}");
        paths.push(fixture.dir.clone());
    }
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let path = std::env::join_paths(paths).unwrap();
    move || {
        let mut command = Command::new(&compiler);
        command.env("PATH", &path);
        command
    }
}

#[test]
fn checked_catalog_proofs_are_erased_before_native_execution() {
    let source = "use @vesper-std/verify::{Int,ghost_calc,while_verified};
        @proof fn chain(x:Int) {ghost calc {x*x == x*x+0; <= x*x+1 }}
        fn down(n:u8)->u8 ensures result==0 {
            let mut i=n;
            while i>0 invariant i<=n decreases i {i=wrapping_sub(i,1);};
            i
        }
        pub fn main()->u64 {if down(8)==0 {42} else {0}}";
    let fixture = Fixture::new(source);
    let package = fixture.dir.join("program");
    fs::create_dir_all(package.join("src")).unwrap();
    let module = package.join("src/main.ves");
    fs::copy(&fixture.path, &module).unwrap();
    let verify = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("packages/vesper-std/verify");
    let verify = verify.canonicalize().unwrap();
    fs::write(package.join("Loom.toml"), format!(
        "[package]\nname = \"@local/proof\"\nversion = \"0.1.0\"\nedition = \"2026\"\nlicense = \"MIT OR Apache-2.0\"\ncapability_ceiling = [\"Fail\", \"Alloc\"]\n[dependencies]\n\"@vesper-std/verify\" = {{ version = \"^0.1\", path = {:?} }}\n",verify.display().to_string()
    )).unwrap();
    let compiler = proof_commands(&fixture);
    for path in [&fixture.path, &package] {
        for command in ["run", "jit"] {
            let result = output(compiler().arg(command).arg(path));
            assert!(
                result.status.success(),
                "{command} {path:?}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), "42");
        }
    }
    for (from, to, reason) in [
        ("x*x+1", "0", "proof obligation refuted"),
        ("x*x+1", "bad", "invalid or unsupported proof"),
        ("i<=n", "i<n", "loop invariant refuted"),
        ("wrapping_sub(i,1)", "i", "decreasing measure refuted"),
        ("result==0", "result==1", "proof obligation refuted"),
    ] {
        let invalid = source.replace(from, to);
        fs::write(&module, &invalid).unwrap();
        let result = output(compiler().arg("check").arg(&package).arg("--json"));
        assert!(!result.status.success(), "{invalid}");
        let errors: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(
            errors[0]["message"].as_str().unwrap().contains(reason),
            "{errors}"
        );
        let span = &errors[0]["span"];
        let start = span["start"].as_u64().unwrap() as usize;
        let end = span["end"].as_u64().unwrap() as usize;
        assert!(!invalid[start..end].is_empty(), "{errors}");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn forge_migrates_legacy_expression_macro_source() {
    let source =
        "macro twice(/* slot */ $x: expr) -> expr { quote { wrapping_add(/* body */ $x, $x) } }
fn main() -> u64 { twice!(21) }";
    let original = Fixture::new(source);
    let migrated = output(
        Command::new(binary())
            .args(["forge", "migrate"])
            .arg(&original.path),
    );
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let text = String::from_utf8(migrated.stdout).unwrap();
    assert!(text.contains("sugar twice: call"));
    assert!(text.contains("$x:expr_syntax"));
    assert!(text.contains("/* slot */"));
    assert!(text.contains("/* body */"));
    let file = Fixture::new(&text);
    let result = output(Command::new(binary()).arg("run").arg(&file.path));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "42");
}

#[test]
fn forge_migrates_consuming_macro_argument_places() {
    let source = r#"
linear struct Ticket {}
macro keep($x:expr) -> expr { quote { $x } }
fn transfer(sink ticket: Ticket) -> Ticket { keep!((/* ownership */ ticket)) }
fn finish(sink ticket: Ticket) -> u64 { let Ticket {} = ticket; 40 }
fn read(n: u64) -> u64 { keep!(n) }
fn main() -> u64 { wrapping_add(finish(transfer(Ticket {})), read(2)) }
"#;
    let original = Fixture::new(source);
    let migrated = output(
        Command::new(binary())
            .args(["forge", "migrate"])
            .arg(&original.path),
    );
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let text = String::from_utf8(migrated.stdout).unwrap();
    assert!(text.contains("rule (keep!(sink $x:place))"));
    assert!(text.contains("keep!(sink (/* ownership */ ticket))"));
    assert!(text.contains("keep!(n)"));
    let fixture = Fixture::new(&text);
    let evaluated = output(Command::new(binary()).arg("run").arg(&fixture.path));
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");
}

#[test]
fn forge_migrates_legacy_macros_in_mixed_sugar_source() {
    use std::fmt::Write;

    // Each declaration has two backticks, so the core lexer would exhaust
    // its 128-diagnostic budget before reaching the legacy call.
    let mut source = String::new();
    for index in 0..65 {
        let operator = format!(".{index:07b}").replace('0', "+").replace('1', "-");
        writeln!(
            source,
            "sugar op_{index}: infix(`{operator}`, additive, left) {{ rule ($a:expr {operator} $b:expr) => {{ $b }} }}"
        )
        .unwrap();
    }
    source.push_str(
        r#"
sugar twice: call { rule (twice!($x:expr_syntax)) => { wrapping_add($x, $x) } }
macro keep($x:expr) -> expr { quote { $x } }
fn main() -> u64 { keep!(twice!(21)) }
"#,
    );
    let fixture = Fixture::new(&source);
    let rejected = output(Command::new(binary()).arg("check").arg(&fixture.path));
    assert!(!rejected.status.success());
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(diagnostic.contains("E0145"), "{diagnostic}");
    assert!(diagnostic.contains("vesper forge migrate"), "{diagnostic}");
    let migrated = output(
        Command::new(binary())
            .args(["forge", "migrate"])
            .arg(&fixture.path),
    );
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    let migrated = String::from_utf8(migrated.stdout).unwrap();
    assert!(migrated.contains("sugar op_64: infix"));
    assert!(migrated.contains("sugar twice: call"));
    assert!(migrated.contains("sugar keep: call"));
    assert!(migrated.contains("keep!(twice!(21))"));
    let fixture = Fixture::new(&migrated);
    let evaluated = output(Command::new(binary()).arg("run").arg(&fixture.path));
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");
}

#[test]
fn source_sugar_runs_and_builds_through_the_normal_compiler() {
    let source = "sugar take_right: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { $b } }\nfn main() -> i64 { 1 .+ 42 }";
    let snapshot =
        vesper::forge_frontend::check_compiler_source(source, Default::default()).unwrap();
    assert!(snapshot.world().functions.contains_key("main"));
    assert!(!snapshot.source().contains("sugar take_right"));
    assert!(vesper::tooling::frontend::check_source(source, Default::default()).is_err());
    let fixture = Fixture::new(source);
    let checked = output(
        Command::new(binary())
            .arg("check")
            .arg(&fixture.path)
            .arg("--json"),
    );
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let evaluated = output(Command::new(binary()).arg("run").arg(&fixture.path));
    assert!(
        evaluated.status.success(),
        "{}",
        String::from_utf8_lossy(&evaluated.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");

    let object = fixture.dir.join("main.wasm");
    let built = output(
        Command::new(binary())
            .args(["build", "--target", "wasm32-wasip2"])
            .arg(&fixture.path)
            .arg("-o")
            .arg(&object),
    );
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    assert!(fs::read(object).unwrap().starts_with(b"\0asm"));

    let bad = Fixture::new(&source.replace("1 .+ 42", "1 .+ true"));
    let rejected = output(
        Command::new(binary())
            .arg("check")
            .arg(&bad.path)
            .arg("--json"),
    );
    assert!(!rejected.status.success());
    let diagnostics: Vec<Value> = serde_json::from_slice(&rejected.stdout).unwrap();
    assert!(
        diagnostics
            .iter()
            .any(|d| d["code"].as_str().is_some_and(|c| c.starts_with("E02"))),
        "{diagnostics:?}"
    );
}
