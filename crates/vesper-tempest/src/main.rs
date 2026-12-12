use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::Path;
use vesper_tempest::{WORKER, run, serve};

const DEFAULT_NODES: u32 = 5;
const DEFAULT_SEED: u64 = 1;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (nodes, seed) = match args.as_slice() {
        [mode, port, id, nodes, path] if mode == WORKER => {
            return serve(port.parse()?, id.parse()?, nodes.parse()?, Path::new(path));
        }
        [] => (DEFAULT_NODES, DEFAULT_SEED),
        [nodes, seed] | [nodes, seed, _] => (nodes.parse()?, seed.parse()?),
        _ => bail!("usage: vesper-tempest [NODES SEED [HISTORY_FILE]]"),
    };
    let report = run(&std::env::current_exe()?, nodes, seed)
        .with_context(|| format!("Tempest swarm: nodes={nodes} seed={seed}"))?;
    if let [_, _, path] = args.as_slice() {
        std::fs::File::create_new(path)?.write_all(&report.wire_history)?;
    }
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
