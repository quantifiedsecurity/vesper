//! Malformed, oversized and failing guests: rejected by the real sandbox
//! or the runner, with nothing published and no expansion accepted.

mod common;

use common::*;
use vesper_forge::*;
use vesper_forge_runner::*;
use vesper_loom_sandbox::{SandboxError, transport::TransportViolation};

fn request(entry: &str) -> MacroRequest {
    MacroRequest::new(COMPONENT.to_vec(), MacroKind::ProcMacro, entry)
}

fn run(w: &World, req: &MacroRequest) -> Result<MacroOutcome, RunnerError> {
    let ctx = context(req, vec![], vec![]);
    let mut s = ctx.open_session(SessionId(1)).unwrap();
    expand(&mut s, &w.runner, req, "", "", ExecOptions::default())
}

fn transport(e: &RunnerError) -> &TransportViolation {
    match e {
        RunnerError::Sandbox(SandboxError::Transport { violation, .. }) => violation,
        other => panic!("expected a transport rejection, got {other}"),
    }
}

#[test]
fn malformed_and_oversized_packed_results_are_rejected_unpublished() {
    let w = World::new();
    let mut small = request("flood").with_args(["9"]);
    small.limits.transport.max_tokens = 8;
    assert!(matches!(
        transport(&run(&w, &small).unwrap_err()),
        TransportViolation::TooManyTokens { count: 9, limit: 8 }
    ));
    // At the limit it is fine (and the output is just unbound names).
    let mut at = request("flood").with_args(["8"]);
    at.limits.transport.max_tokens = 8;
    assert!(run(&w, &at).unwrap().rejection().is_some());
    let published = w.records();
    assert_eq!(published, 1);

    for (entry, check) in [
        (
            "alias-bomb",
            (|v: &TransportViolation| matches!(v, TransportViolation::TooManyTokens { .. }))
                as fn(&TransportViolation) -> bool,
        ),
        ("bad-slice", |v| {
            matches!(v, TransportViolation::SliceOutOfBounds { .. })
        }),
        ("bad-utf8", |v| {
            matches!(v, TransportViolation::InvalidUtf8 { .. })
        }),
        ("error-with-tokens", |v| {
            matches!(v, TransportViolation::TokensInFailure { .. })
        }),
        ("unbalanced", |v| {
            matches!(v, TransportViolation::UnbalancedDelimiters { .. })
        }),
    ] {
        let err = run(&w, &request(entry)).unwrap_err();
        assert!(check(transport(&err)), "{entry}: {err}");
    }
    // Text amplification is rejected by bytes even under a token limit
    // that admits it.
    let mut caps = RunnerLimits::default();
    caps.transport.max_tokens = 100_000;
    let wide = w.reopen(engine()).with_caps(caps);
    let mut bomb = request("alias-bomb");
    bomb.limits.transport.max_tokens = 100_000;
    let ctx = context(&bomb, vec![], vec![]);
    let mut s = ctx.open_session(SessionId(1)).unwrap();
    let err = expand(&mut s, &wide, &bomb, "", "", ExecOptions::default()).unwrap_err();
    assert!(matches!(
        transport(&err),
        TransportViolation::TooMuchText { .. }
    ));
    assert_eq!(w.records(), published, "nothing hostile was published");
}

#[test]
fn failed_guests_publish_nothing() {
    let w = World::new();
    for entry in ["fail", "error-diagnostic"] {
        let err = run(&w, &request(entry)).unwrap_err();
        assert!(
            matches!(&err, RunnerError::GuestFailed { diagnostics } if !diagnostics.is_empty()),
            "{entry}: {err}"
        );
    }
    assert!(matches!(
        run(&w, &request("panic")).unwrap_err(),
        RunnerError::Sandbox(SandboxError::Trap { .. })
    ));
    let mut spin = request("spin");
    spin.limits.fuel = 5_000_000;
    assert!(matches!(
        run(&w, &spin).unwrap_err(),
        RunnerError::Sandbox(SandboxError::FuelExhausted { limit: 5_000_000 })
    ));
    let mut write = request("write-out");
    write.limits.max_output_entries = 4;
    write.limits.max_output_bytes = 1024;
    assert!(matches!(
        run(&w, &write).unwrap_err(),
        RunnerError::OutputFilesWritten { files } if files[0].path == "stray.txt"
    ));
    assert!(matches!(
        run(&w, &request("no-such-entry")).unwrap_err(),
        RunnerError::GuestFailed { .. }
    ));
    assert_eq!(w.records(), 0);
}

/// A failed run consumes and closes the expansion it minted: it can never
/// be finished later or serve as a parent site. Nesting under an accepted
/// expansion works and intersects both macros' policies.
#[test]
fn failed_runs_close_their_expansion() {
    let w = World::new();
    let pure = w.template("t", "hash_into(1)");
    let ok_req = w.template_request(&pure);
    let fail_req = request("fail");
    let mut ctx = context(&ok_req, vec![], vec![]);
    // OTHER_MACRO runs the failing entry; DERIVE_MACRO the pure template.
    ctx.bindings.push(MacroBinding::for_component(
        OTHER_MACRO,
        &fail_req.component,
        fail_req.kind,
        &fail_req.entry,
    ));
    ctx.macro_policies.push(MacroPolicy {
        macro_def: OTHER_MACRO,
        version: 1,
        emits: vec![],
    });
    let mut s = ctx.open_session(SessionId(1)).unwrap();
    let call = |macro_def, site, request| MacroCall {
        macro_def,
        site,
        input: vec![],
        before: vec![],
        after: vec![],
        request,
    };
    let err = s
        .expand(
            &w.runner,
            call(OTHER_MACRO, InvocationSite::Source(APP), &fail_req),
            ExecOptions::default(),
        )
        .unwrap_err();
    assert!(matches!(err, RunnerError::GuestFailed { .. }));
    let failed: ExpansionId =
        serde_json::from_value(serde_json::json!({"session": 1, "index": 0})).unwrap();
    assert!(
        s.host().expansion(failed).is_ok(),
        "the failed run minted it"
    );

    let parent = s
        .expand(
            &w.runner,
            call(DERIVE_MACRO, InvocationSite::Source(APP), &ok_req),
            ExecOptions::default(),
        )
        .unwrap();
    assert_eq!(parent.expansion.unwrap().index(), 1);
    // The failed expansion cannot be a parent site.
    let under_failed = s
        .expand(
            &w.runner,
            call(DERIVE_MACRO, InvocationSite::Expansion(failed), &ok_req),
            ExecOptions::default(),
        )
        .unwrap();
    assert!(matches!(
        under_failed.rejection(),
        Some(Rejection::Hygiene(ForgeError::ExpansionNotFinished(x))) if *x == failed
    ));
    // Nesting under the accepted expansion is supported.
    let nested = s
        .expand(
            &w.runner,
            call(
                DERIVE_MACRO,
                InvocationSite::Expansion(parent.expansion.unwrap()),
                &ok_req,
            ),
            ExecOptions::default(),
        )
        .unwrap();
    let audit = &nested
        .accepted()
        .expect("nested pure output")
        .accepted
        .audit;
    assert_eq!(audit.policies.len(), 2, "both expansions are stamped");
    assert_eq!(w.records(), 1, "only the successful execution is recorded");
}

#[test]
fn only_approved_expansions_can_delegate_to_a_private_child() {
    let w = World::new();
    let dir = w.template("outer", "connect()");
    std::fs::write(dir.join("inner.vsp"), "hash_into(1)").unwrap();
    let outer = w.template_request(&dir);
    let inner = outer.clone().with_args(["/in/tpl/inner.vsp"]);
    let private = d(DERIVE, 20);
    let mut ctx = context(&outer, vec![], vec![]);
    ctx.registry
        .add_definition(DefInfo {
            id: private,
            path: "@vesper-wire/derive::private".into(),
            kind: DefKind::Macro,
            visibility: Visibility::Package,
        })
        .unwrap();
    let mut child = ctx.bindings[0].clone();
    child.macro_def = private;
    ctx.bindings.push(child);
    ctx.macro_policies.push(MacroPolicy {
        macro_def: private,
        version: 1,
        emits: vec![],
    });
    let call = |site| MacroCall {
        macro_def: private,
        site,
        input: vec![],
        before: vec![],
        after: vec![],
        request: &inner,
    };
    let options = ExecOptions::default();
    let mut s = ctx.open_session(SessionId(1)).unwrap();
    // Application code has no direct access to this macro.
    let direct = s
        .expand(&w.runner, call(InvocationSite::Source(APP)), options)
        .unwrap();
    assert!(direct.rejection().is_some() && direct.execution.is_none());
    for status in [CacheStatus::Miss, CacheStatus::Hit] {
        let parent = expand(&mut s, &w.runner, &outer, "", "", options).unwrap();
        assert_eq!(parent.execution.as_ref().unwrap().status, status);
        assert!(matches!(parent.rejection(), Some(Rejection::Authority(_))));
        let id = parent.expansion.unwrap();
        let denied = s
            .expand(&w.runner, call(InvocationSite::Expansion(id)), options)
            .unwrap();
        assert!(
            matches!(
                denied.rejection(),
                Some(Rejection::Hygiene(ForgeError::ExpansionNotFinished(site))) if *site == id
            ),
            "nested verdict {:?}, execution {:?}",
            denied.verdict,
            denied.execution
        );
        assert!(denied.execution.is_none() && denied.expansion.is_none());
        assert_eq!(w.executions(), 1);
        assert_eq!(w.records(), 1);
    }
    // With both policies permitting the parent, its raw cache hit can
    // delegate to the private macro and read the declared input.
    ctx.macro_policies[0].emits = vec![exact(net())];
    ctx.ceilings[0].grants = vec![exact(net())];
    let mut allowed = ctx.open_session(SessionId(2)).unwrap();
    let parent = expand(&mut allowed, &w.runner, &outer, "", "", options).unwrap();
    assert!(parent.accepted().is_some());
    assert_eq!(parent.execution.as_ref().unwrap().status, CacheStatus::Hit);
    let nested = allowed
        .expand(
            &w.runner,
            call(InvocationSite::Expansion(parent.expansion.unwrap())),
            options,
        )
        .unwrap();
    assert!(nested.accepted().is_some());
    assert_eq!(w.executions(), 2);
    // Even a warm child cache cannot be consulted via a rejected parent.
    let bad = expand(&mut s, &w.runner, &outer, "", "", options).unwrap();
    let blocked = s
        .expand(
            &w.runner,
            call(InvocationSite::Expansion(bad.expansion.unwrap())),
            options,
        )
        .unwrap();
    assert!(blocked.rejection().is_some() && blocked.execution.is_none());
    std::fs::write(dir.join("t.vsp"), "unresolved()").unwrap();
    let unresolved = expand(&mut allowed, &w.runner, &outer, "", "", options).unwrap();
    assert!(matches!(
        unresolved.rejection(),
        Some(Rejection::Hygiene(_))
    ));
    let blocked = allowed
        .expand(
            &w.runner,
            call(InvocationSite::Expansion(unresolved.expansion.unwrap())),
            options,
        )
        .unwrap();
    assert!(blocked.rejection().is_some() && blocked.execution.is_none());
    assert_eq!(w.executions(), 3);
}

#[test]
fn argument_slots_and_bytes_are_bounded_before_expansion() {
    let w = World::new();
    let mut req = request("template");
    let slots = req.entry.len();
    req.limits.transport.max_text_bytes = slots;
    req.args = vec![String::new(); slots];
    req.validate(w.runner.caps()).unwrap();
    req.args.push(String::new());
    assert!(matches!(
        run(&w, &req),
        Err(RunnerError::Request(RequestError::LimitAboveCap {
            field: "argument_count",
            ..
        }))
    ));
    req.args = vec!["a".into()];
    assert!(matches!(
        run(&w, &req),
        Err(RunnerError::Request(RequestError::LimitAboveCap {
            field: "invocation_text_bytes",
            ..
        }))
    ));
    req.limits.transport.max_text_bytes += 1;
    req.validate(w.runner.caps()).unwrap();
    assert_eq!(w.executions(), 0);
    assert_eq!(w.records(), 0);
}

#[test]
fn requests_beyond_the_runner_caps_are_refused_before_running() {
    let w = World::new();
    let mut big = request("template");
    big.limits.transport.max_tokens = w.runner.caps().transport.max_tokens + 1;
    assert!(matches!(
        run(&w, &big).unwrap_err(),
        RunnerError::Request(RequestError::LimitAboveCap {
            field: "transport.max_tokens",
            ..
        })
    ));
    let mut mem = request("template");
    mem.limits.max_memory_bytes = w.runner.caps().max_memory_bytes + 1;
    assert!(matches!(
        run(&w, &mem).unwrap_err(),
        RunnerError::Request(RequestError::LimitAboveCap { .. })
    ));
    let mut zero = request("template");
    zero.limits.fuel = 0;
    assert!(matches!(
        run(&w, &zero).unwrap_err(),
        RunnerError::Request(RequestError::ZeroLimit { field: "fuel" })
    ));
    for guest in ["/out", "/out/x", "in", "/in/../x", "/"] {
        let r = request("template").with_input(w.dir.path(), guest);
        assert!(
            matches!(
                run(&w, &r).unwrap_err(),
                RunnerError::Request(RequestError::Mount { .. })
            ),
            "{guest}"
        );
    }
    let nested = request("template")
        .with_input(w.template("a", ""), "/in/a")
        .with_input(w.template("b", ""), "/in/a/b");
    assert!(matches!(
        run(&w, &nested).unwrap_err(),
        RunnerError::Request(RequestError::Mount { .. })
    ));
    // Inputs may not overlap the store or scratch area.
    let r = request("template").with_input(w.runner.store().root(), "/in/store");
    assert!(matches!(
        run(&w, &r).unwrap_err(),
        RunnerError::Request(RequestError::LayoutOverlap { .. })
    ));
    // A record bound larger than the cap is refused up front.
    let tight = RunnerLimits {
        max_record_bytes: 1024,
        ..RunnerLimits::default()
    };
    let runner = w.reopen(engine()).with_caps(tight);
    let req = request("template");
    let ctx = context(&req, vec![], vec![]);
    let mut s = ctx.open_session(SessionId(1)).unwrap();
    assert!(matches!(
        expand(&mut s, &runner, &req, "", "", ExecOptions::default()).unwrap_err(),
        RunnerError::Request(RequestError::RecordBoundTooLarge { .. })
    ));
    assert_eq!(w.records(), 0);
}

#[test]
fn input_token_stream_limits_apply_before_execution() {
    let w = World::new();
    let dir = w.template("t", "$input");
    let mut req = w.template_request(&dir);
    req.limits.transport.max_tokens = 2;
    let ctx = context(&req, vec![], vec![]);
    let mut s = ctx.open_session(SessionId(1)).unwrap();
    let before = w.executions();
    let err = expand(&mut s, &w.runner, &req, "a b c", "", ExecOptions::default()).unwrap_err();
    assert!(matches!(
        transport(&err),
        TransportViolation::TooManyTokens { count: 3, limit: 2 }
    ));
    assert_eq!(w.executions(), before);
}

#[test]
fn execute_revalidates_against_the_executing_runners_caps() {
    let w = World::new();
    let dir = w.template("t", "hash_into(1)");
    let req = w.template_request(&dir);
    let prepared = w.runner.prepare(&req, vec![]).unwrap();
    let caps = RunnerLimits {
        max_memory_bytes: req.limits.max_memory_bytes - 1,
        ..RunnerLimits::default()
    };
    let strict = w.reopen(engine()).with_caps(caps);
    assert!(matches!(
        strict
            .execute(&prepared, ExecOptions::default())
            .unwrap_err(),
        RunnerError::Request(RequestError::LimitAboveCap {
            field: "max_memory_bytes",
            ..
        })
    ));
    assert_eq!(w.records(), 0);
}

#[test]
fn runner_bounds_each_runtime_resource_before_even_a_verified_hit() {
    let w = World::new();
    let req = w.template_request(&w.template("t", "hash_into(1)"));
    let prepared = w.runner.prepare(&req, vec![]).unwrap();
    let outcome = w.runner.execute(&prepared, ExecOptions::default()).unwrap();
    assert_eq!(outcome.status, CacheStatus::Miss);
    let limits = &req.limits;
    let caps = RunnerLimits::default();
    for (field, tight) in [
        (
            "fuel",
            RunnerLimits {
                max_fuel: limits.fuel - 1,
                ..caps
            },
        ),
        (
            "max_table_elements",
            RunnerLimits {
                max_table_elements: limits.max_table_elements - 1,
                ..caps
            },
        ),
        (
            "max_instances",
            RunnerLimits {
                max_instances: limits.max_instances - 1,
                ..caps
            },
        ),
        (
            "max_memories",
            RunnerLimits {
                max_memories: limits.max_memories - 1,
                ..caps
            },
        ),
        (
            "max_tables",
            RunnerLimits {
                max_tables: limits.max_tables - 1,
                ..caps
            },
        ),
        (
            "max_output_entries",
            RunnerLimits {
                max_output_entries: limits.max_output_entries - 1,
                ..caps
            },
        ),
        (
            "wall_clock_backstop",
            RunnerLimits {
                max_wall_clock_backstop: limits.wall_clock_backstop
                    - std::time::Duration::from_nanos(1),
                ..caps
            },
        ),
    ] {
        let strict = w.reopen(engine()).with_caps(tight);
        assert!(matches!(strict.prepare(&req, vec![]),
            Err(RunnerError::Request(RequestError::LimitAboveCap {field: failed, ..})) if failed == field));
        assert!(matches!(strict.execute(&prepared, ExecOptions::default()),
            Err(RunnerError::Request(RequestError::LimitAboveCap {field: failed, ..})) if failed == field));
    }
    let mut too_large = req.clone();
    too_large.limits.max_output_bytes = caps.max_output_bytes + 1;
    assert!(matches!(
        w.runner.prepare(&too_large, vec![]),
        Err(RunnerError::Request(RequestError::LimitAboveCap {
            field: "max_output_bytes",
            ..
        }))
    ));
    assert_eq!(w.executions(), 1);
    assert_eq!(w.records(), 1);
}
