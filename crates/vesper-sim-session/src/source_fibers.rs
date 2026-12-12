//! Run checked source on Crucible's step machine. Each task owns exactly one
//! evaluator continuation. Rebuilding a DPOR prefix starts new machines, never
//! copies a continuation, and drops abandoned ones through the host protocol.
use crate::{CheckedProgram, Execution, Pass, Suspension, Type, Value};
use std::collections::BTreeMap;
use vesper_crucible::{
    ExploreConfig, Footprint, IoRequest, IoResult, Proc, PropError, SimFiber, SimStep, StepCx,
    Wake, explore_dpor, explore_exhaustive, replay_schedule, run_workers,
};

const SCHED: &str = "Sched";
pub const SIM_OPTION: &str = "--sim";
const SHARED: &str = "Shared";
const SPAWN: &str = "spawn";
const CANCEL: &str = "cancel";
const CANCELLED: &str = "cancelled";
const YIELD: &str = "yield_now";
const SLEEP: &str = "sleep";
const IO: &str = "io";
const IO_AFTER: &str = "io_after";
const TICK: &str = "tick";
const READ: &str = "read";
const WRITE: &str = "write";
const WORD: &str = "u64";
const BITS: u32 = u64::BITS;
const BOOL: &str = "bool";
const STRING: &str = "Str";
const FAILURE: &str = "source fiber";
const MAIN: &str = "main";
const TEST_PREFIX: &str = "test_";
const USAGE: &str = "usage: vesper test --sim FILE [--entry NAME] [--seed N] [--workers N] [--compare] [--replay ID,ID,...] [--max-depth N] [--max-executions N] [--fuel N]";

#[derive(Default)]
struct State {
    cells: BTreeMap<u64, u64>,
    failures: BTreeMap<usize, String>,
}

impl State {
    fn observe(&self) -> Result<&BTreeMap<u64, u64>, PropError> {
        if let Some((id, detail)) = self.failures.first_key_value() {
            return Err(PropError::fail(FAILURE, format!("task {id}: {detail}")));
        }
        Ok(&self.cells)
    }
}

enum Action {
    Begin(String, Vec<Value>),
    Spawn(String, Vec<Value>),
    Cancel(usize),
    Cancelled,
    Yield,
    Sleep(u64),
    Io(IoRequest),
    ResumeIo,
    Read(u64),
    Write(u64, u64),
}

fn check_entry(program: &CheckedProgram, entry: &str, args: &[Value]) -> Result<(), String> {
    let world = program.world();
    let f = world
        .functions
        .get(entry)
        .ok_or_else(|| format!("unknown fiber '{entry}'"))?;
    if !f.generics.is_empty()
        || f.params.len() != args.len()
        || f.params
            .iter()
            .any(|p| p.pass != Pass::In || p.ty != Type::named(WORD))
        || (f.result != Type::unit() && f.result != Type::named(BOOL))
        || f.effects.tail.is_some()
    {
        return Err(format!(
            "'{entry}' must be a concrete fiber taking {} u64 arguments and returning bool or ()",
            args.len()
        ));
    }
    for e in &f.effects.instances {
        let Some(d) = world.effects.get(&e.name) else {
            return Err(format!("unknown effect {}", e.name));
        };
        if !d.linear || !d.generics.is_empty() || !matches!(e.name.as_str(), SCHED | SHARED) {
            return Err(format!("unsupported simulation effect {}", e.name));
        }
        for op in &d.ops {
            let params = op.params.iter().map(|p| p.ty.name()).collect::<Vec<_>>();
            let expected = match (e.name.as_str(), op.name.as_str(), params.as_slice()) {
                (SCHED, SPAWN, [STRING] | [STRING, WORD]) | (SHARED, READ, [WORD]) => {
                    Type::named(WORD)
                }
                (SCHED, CANCELLED, []) => Type::named(BOOL),
                (SCHED, SLEEP, [WORD]) => Type::unit(),
                (SCHED, IO, [WORD]) | (SCHED, IO_AFTER, [WORD, WORD]) => Type::named(WORD),
                (SCHED, CANCEL, [WORD]) | (SCHED, YIELD, []) | (SHARED, WRITE, [WORD, WORD]) => {
                    Type::unit()
                }
                _ => {
                    return Err(format!(
                        "unsupported simulation operation {}::{}",
                        e.name, op.name
                    ));
                }
            };
            if op.result != expected
                || op
                    .params
                    .iter()
                    .any(|p| p.pass != Pass::In || p.ty != Type::named(p.ty.name()))
            {
                return Err(format!("bad simulation signature {}::{}", e.name, op.name));
            }
        }
    }
    Ok(())
}

struct Fiber<'a> {
    program: &'a CheckedProgram,
    fuel: u64,
    action: Action,
    pending: Option<Suspension<'a>>,
    child: Option<Box<Self>>,
}

impl<'a> Fiber<'a> {
    fn new(program: &'a CheckedProgram, fuel: u64, entry: String, args: Vec<Value>) -> Self {
        Self {
            program,
            fuel,
            action: Action::Begin(entry, args),
            pending: None,
            child: None,
        }
    }

    // Decode at suspension, before DPOR asks for the next footprint. A
    // resumed function can branch and choose a different object at every step.
    fn suspend(&mut self, token: Suspension<'a>) -> Result<(), String> {
        let r = token.request();
        self.action = match (
            r.effect.as_str(),
            r.operation.as_str(),
            r.arguments.as_slice(),
        ) {
            (SCHED, SPAWN, [Value::String(name), args @ ..]) => {
                check_entry(self.program, name, args)?;
                Action::Spawn(name.clone(), args.to_vec())
            }
            (SCHED, CANCEL, [Value::UInt(id, BITS)]) => {
                Action::Cancel(usize::try_from(*id).map_err(|_| "invalid cancellation target")?)
            }
            (SCHED, CANCELLED, []) => Action::Cancelled,
            (SCHED, YIELD, []) => Action::Yield,
            (SCHED, SLEEP, [Value::UInt(ns, BITS)]) => Action::Sleep(*ns),
            (SCHED, IO, [Value::UInt(bytes, BITS)]) => Action::Io(IoRequest::External {
                result: IoResult::Success { bytes: *bytes },
            }),
            (SCHED, IO_AFTER, [Value::UInt(ns, BITS), Value::UInt(bytes, BITS)]) => {
                Action::Io(IoRequest::Scheduled {
                    delay_ns: *ns,
                    result: IoResult::Success { bytes: *bytes },
                })
            }
            (SHARED, READ, [Value::UInt(key, BITS)]) => Action::Read(*key),
            (SHARED, WRITE, [Value::UInt(key, BITS), Value::UInt(v, BITS)]) => {
                Action::Write(*key, *v)
            }
            _ => return Err(format!("invalid request {}::{}", r.effect, r.operation)),
        };
        self.pending = Some(token);
        Ok(())
    }

    fn advance(&mut self, state: &mut State, cx: &mut StepCx) -> Result<SimStep, String> {
        let action = std::mem::replace(&mut self.action, Action::Yield);
        let result = if let Action::Begin(name, args) = action {
            let mut runtime = self.program.runtime();
            runtime.fuel = self.fuel;
            // Keep the evaluator's optimized default. The self-hosted
            // sim-host accepts only that representation of a checked task.
            runtime.begin_external(&name, args)?
        } else {
            let value = match action {
                Action::Spawn(name, args) => {
                    self.child = Some(Box::new(Self::new(self.program, self.fuel, name, args)));
                    Value::UInt(cx.spawn() as u64, BITS)
                }
                Action::Cancel(id) => {
                    cx.request_cancel(id);
                    Value::Tuple(vec![])
                }
                Action::Cancelled => Value::Bool(cx.cancel_requested()),
                Action::Yield => Value::Tuple(vec![]),
                // Keep the suspension until its completion has been delivered.
                // Sleep resumes with unit, just like a yield.
                Action::Sleep(ns) => return Ok(SimStep::Sleep { ns }),
                Action::Io(request) => {
                    self.action = Action::ResumeIo;
                    return Ok(SimStep::Io(request));
                }
                Action::ResumeIo => match cx.reason() {
                    Wake::ExternalIo {
                        result: IoResult::Success { bytes },
                        ..
                    }
                    | Wake::ScheduledIo {
                        result: IoResult::Success { bytes },
                        ..
                    } => Value::UInt(bytes, BITS),
                    _ => return Err("missing I/O completion".into()),
                },
                Action::Read(key) => {
                    cx.read(key);
                    Value::UInt(state.cells.get(&key).copied().unwrap_or_default(), BITS)
                }
                Action::Write(key, value) => {
                    cx.write(key);
                    state.cells.insert(key, value);
                    Value::Tuple(vec![])
                }
                Action::Begin(..) => unreachable!(),
            };
            self.pending
                .take()
                .ok_or("missing suspension")?
                .resume(value)?
        };
        match result {
            Execution::Suspended(token) => {
                self.suspend(token)?;
                Ok(SimStep::Yield)
            }
            Execution::Complete(Value::Bool(true)) => Ok(SimStep::Done),
            Execution::Complete(Value::Tuple(t)) if t.is_empty() => Ok(SimStep::Done),
            Execution::Complete(v) => Err(format!("returned {v}")),
        }
    }
}

impl SimFiber<State> for Fiber<'_> {
    fn footprint(&self) -> Footprint {
        let f = Footprint::none();
        match self.action {
            Action::Spawn(..) => f.spawn(),
            Action::Cancel(id) => f.cancel(id),
            Action::Read(key) => f.read(key),
            Action::Write(key, _) => f.write(key),
            _ => f,
        }
    }

    fn step(&mut self, state: &mut State, cx: &mut StepCx) -> Result<SimStep, PropError> {
        // Observe failures at the leaf so that a failing resume still commits
        // its preceding spawn/cancel, and replay checks the entire schedule.
        Ok(self.advance(state, cx).unwrap_or_else(|detail| {
            state.failures.insert(cx.task(), detail);
            SimStep::Done
        }))
    }

    fn take_spawned(&mut self) -> Option<Self> {
        self.child.take().map(|child| *child)
    }
}

fn encode(schedule: &[Proc]) -> String {
    schedule
        .iter()
        .map(|p| match p {
            Proc::Task(i) => i.to_string(),
            Proc::Timer { task, seq } => format!("{TICK}:{task}:{seq}"),
            Proc::Io { task, seq, choice } => format!("{IO}:{task}:{seq}:{choice}"),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn decode(part: &str) -> Option<Proc> {
    match part.split(':').collect::<Vec<_>>().as_slice() {
        [id] => Some(Proc::Task(id.parse().ok()?)),
        [TICK, task, seq] => Some(Proc::Timer {
            task: task.parse().ok()?,
            seq: seq.parse().ok()?,
        }),
        [IO, task, seq, choice] => Some(Proc::Io {
            task: task.parse().ok()?,
            seq: seq.parse().ok()?,
            choice: choice.parse().ok()?,
        }),
        _ => None,
    }
}

fn explain(error: PropError) -> String {
    match error {
        PropError::Fail(f) => f.to_string(),
        PropError::Invalid(i) => i.to_string(),
    }
}

fn counted(n: u64, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn number(s: &str) -> Result<u64, String> {
    let n = match s.strip_prefix("0x") {
        Some(digits) => u64::from_str_radix(digits, 16),
        None => s.parse(),
    };
    n.map_err(|_| format!("invalid unsigned integer '{s}'"))
}

/// Execute a file of source fibers. A bool result of false, or a runtime
/// failure on any fiber, fails the test including on exact replay.
pub fn run(args: &[String]) -> Result<(), String> {
    let mut config = ExploreConfig::default();
    let mut fuel = crate::machine::DEFAULT_FUEL;
    let (mut path, mut entry, mut workers, mut replay) = (None, None, None, None);
    let mut compare = false;
    let mut it = args.iter().map(String::as_str);
    while let Some(arg) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{arg} requires a value"));
        match arg {
            SIM_OPTION => {}
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--entry" => entry = Some(value()?),
            "--seed" => config.seed = number(value()?)?,
            "--fuel" => fuel = number(value()?)?,
            "--workers" => workers = Some(number(value()?)?),
            "--max-depth" => config.max_depth = number(value()?)?.try_into().map_err(|_| USAGE)?,
            "--max-executions" => config.max_executions = number(value()?)?,
            "--compare" => compare = true,
            "--replay" => replay = Some(value()?),
            file if path.is_none() && !file.starts_with('-') => path = Some(file),
            _ => return Err(USAGE.into()),
        }
    }
    let path = path.ok_or(USAGE)?;
    if replay.is_some() && (compare || workers.is_some()) {
        return Err("--replay selects one exact schedule and cannot be combined with --compare or --workers".into());
    }
    let source = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let program = CheckedProgram::new(source).map_err(|e| e.to_string())?;
    let mut entries = program
        .world()
        .functions
        .keys()
        .filter(|n| n.starts_with(TEST_PREFIX))
        .map(String::as_str)
        .collect::<Vec<_>>();
    if let Some(name) = entry {
        entries = vec![name];
    } else if entries.is_empty() {
        entries.push(MAIN);
    }
    if replay.is_some() && entries.len() != 1 {
        return Err("select a single --entry for replay".into());
    }
    for name in entries {
        check_entry(&program, name, &[])?;
        let setup = || {
            (
                State::default(),
                vec![Fiber::new(&program, fuel, name.into(), vec![])],
            )
        };
        let observe = |state: &State| state.observe().cloned();
        let seed = config.seed;
        let reproduce = |s: &[Proc]| {
            format!(
                "--entry {name} --seed {seed} --fuel {fuel} --max-depth {} --replay {}",
                config.max_depth,
                encode(s)
            )
        };
        if let Some(text) = replay {
            let mut schedule = Vec::new();
            for part in text.split(',') {
                if schedule.len() >= config.max_depth {
                    return Err("replay exceeds --max-depth".into());
                }
                schedule.push(decode(part).ok_or("bad replay step")?);
            }
            let (world, tasks) = setup();
            let trace = replay_schedule(world, tasks, &schedule, None, &config).map_err(explain)?;
            println!(
                "{name}: replayed {} (seed {seed})",
                counted(trace.steps, "step")
            );
            trace.world.observe().map_err(explain)?;
            continue;
        }
        let worker = if let Some(count) = workers {
            let (world, tasks) = setup();
            let (trace, picks) = run_workers(world, tasks, count, &config).map_err(explain)?;
            let stolen: u64 = picks.iter().map(|p| p.stolen).sum();
            println!(
                "{name}: {}, {} stolen, {}",
                counted(count, "worker"),
                counted(stolen, "task"),
                reproduce(&trace.schedule)
            );
            let outcome = match observe(&trace.world) {
                Ok(cells) => Ok(cells),
                Err(PropError::Fail(failure)) => Err(vec![failure]),
                Err(other) => return Err(explain(other)),
            };
            Some((outcome, trace.schedule))
        } else {
            None
        };
        let result = explore_dpor(&config, setup, observe).map_err(|e| e.to_string())?;
        if let Some((outcome, schedule)) = worker
            && !result.outcomes.contains_key(&outcome)
        {
            return Err(format!(
                "worker outcome missing from DPOR: {}",
                reproduce(&schedule)
            ));
        }
        println!(
            "{name}: DPOR {}, {} (seed {seed})",
            counted(result.executions, "schedule"),
            counted(result.outcomes.len() as u64, "outcome")
        );
        if compare {
            let naive = explore_exhaustive(&config, setup, observe).map_err(|e| e.to_string())?;
            println!(
                "{name}: exhaustive {}",
                counted(naive.executions, "schedule")
            );
            if naive.outcome_set() != result.outcome_set() {
                return Err("DPOR and exhaustive outcomes differ".into());
            }
        }
        if let Some((failure, schedule)) = result.first_failure() {
            let file = path.replace('\'', "'\\''");
            return Err(format!(
                "{failure}\nreplay: vesper test --sim '{file}' {}",
                reproduce(schedule)
            ));
        }
    }
    Ok(())
}
