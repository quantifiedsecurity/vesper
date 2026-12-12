//! On-demand measurements of checked buffers. Only the server chooses the
//! executable, staging path, measurement budget and comparison arms.
use super::*;
use crate::{
    ast::{Function, Item, Type},
    lsp::proof_lens::{Stage, child},
};
use std::{path::PathBuf, process::Command, time::Duration};
use vesper_lsp::lens::CancelToken;

pub(crate) const COMMAND: &str = "vesper.runBenchmark";
const COMPILER_ENV: &str = "VESPER_LENS_COMPILER";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FUNCTIONS: usize = 128;
const MAX_SOURCE_BYTES: usize = 256 * 1024;
const EPOCHS: usize = 6;
const SCHEMA: &str = "vesper.bench/1";
const MEASURED: &str = "measured";
const UNIT: &str = "nanoseconds";
const UNAVAILABLE: &str = "unavailable";
const RUN: &str = "Run benchmark";

// The tool still checks the entire scalar kernel and bounds the call graph
// before compiling. Do not perform a JIT compilation to list the lenses.
fn entries(snapshot: &CheckedSource) -> impl Iterator<Item = &Function> {
    let module = &snapshot.parsed().module;
    let scalar = |ty: &Type| {
        *ty == Type::unit()
            || matches!(ty, Type::Named(name, args) if args.is_empty()
            && matches!(name.as_str(), "i64" | "u8" | "u32" | "u64" | "f64" | "bool" | "Unit"))
    };
    let supported = snapshot.source().len() <= MAX_SOURCE_BYTES
        && module.items.len() <= MAX_FUNCTIONS
        && module.model_uses.is_empty()
        && module.trait_bounds.is_empty()
        && module.items.iter().all(|item| matches!(item, Item::Function(f) if
            f.body.is_some() && f.generics.is_empty() && f.effects.instances.is_empty()
            && f.effects.tail.is_none() && scalar(&f.result) && f.params.iter().all(|p| scalar(&p.ty))));
    module.items.iter().filter_map(move |item| match item {
        Item::Function(f)
            if supported
                && f.params.is_empty()
                && f.name.len() <= lens_requests::MAX_FUNCTION_NAME_BYTES =>
        {
            Some(f.as_ref())
        }
        _ => None,
    })
}

pub(crate) struct Job {
    uri: String,
    version: i32,
    function: String,
    source: Arc<str>,
}

pub(super) struct Measurement {
    source: [u8; 32],
    function: String,
    title: String,
}

impl Session {
    pub(super) fn add_benchmarks(
        &self,
        uri: &str,
        doc: &vesper_lsp::Document,
        snapshot: &CheckedSource,
        lenses: &mut Value,
    ) -> Result<(), ServerError> {
        let lenses = lenses.as_array_mut().expect("code lenses are an array");
        for f in entries(snapshot) {
            let at = doc
                .index()
                .position(f.span.start)
                .map_err(|_| ServerError::internal("function span is invalid"))?;
            let pos = json!({"line":at.line,"character":at.character});
            let title = self
                .benchmark
                .as_ref()
                .filter(|m| m.source == snapshot.source_hash() && m.function == f.name)
                .map_or(RUN, |m| m.title.as_str());
            lenses.push(json!({
                "range":{"start":pos,"end":pos},
                "command":{"title":title,"command":COMMAND,
                    "arguments":[{"uri":uri,"version":doc.version(),"function":f.name}]}
            }));
        }
        Ok(())
    }

    pub(super) fn prepare_benchmark(&mut self, params: &Value) -> Result<Job, ServerError> {
        validate_input("workspace/executeCommand", Some(params))?;
        let args = field(object(Some(params))?, "arguments")?
            .as_array()
            .filter(|args| args.len() == 1)
            .ok_or_else(|| ServerError::params("vesper.runBenchmark takes one argument object"))?;
        let arg = object(args.first())?;
        if arg
            .keys()
            .any(|key| !matches!(key.as_str(), "uri" | "version" | "function"))
        {
            return Err(ServerError::params("unknown vesper.runBenchmark argument"));
        }
        let uri = string(field(arg, "uri")?, "uri")?;
        let function = string(field(arg, "function")?, "function")?;
        if function.len() > lens_requests::MAX_FUNCTION_NAME_BYTES {
            return Err(ServerError::params("function name is too long"));
        }
        let version = version(field(arg, "version")?)?;
        if self.document(uri)?.version() != version {
            return Err(ServerError::new(
                CONTENT_MODIFIED,
                "Document version has changed",
            ));
        }
        let snapshot = self.snapshot(uri)?;
        if !entries(&snapshot).any(|f| f.name == function) {
            return Err(ServerError::params("function is not a benchmark entry"));
        }
        // A cancelled worker drops its snapshot without sending a result.
        // A weak reference releases the slot on that path too.
        if self
            .active_benchmark
            .as_ref()
            .is_some_and(|s| s.strong_count() != 0)
        {
            return Err(ServerError::new(
                INVALID_REQUEST,
                "A benchmark is already running",
            ));
        }
        let source = Arc::from(snapshot.source());
        self.active_benchmark = Some(Arc::downgrade(&source));
        Ok(Job {
            uri: uri.into(),
            version,
            function: function.into(),
            source,
        })
    }

    pub(crate) fn finish_benchmark(
        &mut self,
        job: Job,
        result: Result<(Value, String), String>,
    ) -> Result<Value, ServerError> {
        if !self
            .documents
            .get(&job.uri)
            .is_some_and(|doc| doc.version() == job.version && doc.text() == job.source.as_ref())
        {
            return Err(ServerError::new(
                CONTENT_MODIFIED,
                "Document version has changed",
            ));
        }
        let (value, title) = result.unwrap_or_else(|reason| {
            (
                json!({"status":UNAVAILABLE, "reason":reason}),
                "Benchmark unavailable (retry)".into(),
            )
        });
        self.benchmark = Some(Measurement {
            source: *blake3::hash(job.source.as_bytes()).as_bytes(),
            function: job.function,
            title,
        });
        Ok(value)
    }
}

impl Job {
    pub(crate) fn run(&self, cancel: &CancelToken) -> Result<(Value, String), String> {
        let compiler = std::env::var_os(COMPILER_ENV)
            .map(PathBuf::from)
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .filter(|exe| exe.file_stem().is_some_and(|name| name == "vesper"))
            })
            .filter(|path| path.is_absolute())
            .ok_or("benchmark compiler path must be absolute")?;
        let stage = Stage::new()?;
        let source = stage.0.join("kernel.ves");
        std::fs::write(&source, self.source.as_bytes()).map_err(|e| e.to_string())?;
        let mut command = Command::new(compiler);
        command
            .current_dir(&stage.0)
            .arg("bench")
            .arg(source)
            .args([
                "--entry",
                &self.function,
                "--samples",
                &EPOCHS.to_string(),
                "--signed-rank",
                "--json",
            ]);
        let output = child(&mut command, TIMEOUT, cancel)?.ok_or("benchmark cancelled")?;
        let data: Value = serde_json::from_slice(&output).map_err(|e| e.to_string())?;
        let hash = blake3::hash(self.source.as_bytes()).to_hex();
        if data["schema"] != SCHEMA
            || data["status"] != MEASURED
            || data["unit"] != UNIT
            || data["signed_rank"].is_null()
            || ["candidate", "baseline"].iter().any(|arm| {
                data[arm]["entry"] != self.function || data[arm]["source_blake3"] != hash.as_str()
            })
        {
            return Err("benchmark report does not match the request".into());
        }
        let pairs = data["pairs"]
            .as_array()
            .filter(|p| p.len() == EPOCHS)
            .ok_or("invalid benchmark pairs")?;
        let mut ns = 0u128;
        let mut calls = 0u128;
        for pair in pairs {
            ns += u128::from(
                pair["candidate_total_ns"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|n| *n > 0)
                    .ok_or("invalid benchmark time")?,
            );
            calls += u128::from(
                pair["operations_per_arm"]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .ok_or("invalid benchmark operations")?,
            );
        }
        let title = format!("Benchmark: {} ns/op (rerun)", ns.div_ceil(calls));
        Ok((data, title))
    }
}
