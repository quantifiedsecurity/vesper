//! The ported entry points are the Vesper library (port wave P3b lane 6,
//! #1068), which frees what it allocates.
use vesper_chorus::check::{ExploreLimits, explore};
use vesper_chorus::durable::PersistentState;
use vesper_chorus::raft::{Entry, VoteReq};
use vesper_chorus::replog::Replica;
use vesper_chorus::{IMPLEMENTATION, parse_choreography, port_live_allocations, project_all};

/// The library's live-allocation counter is one plain global, so the
/// tests that call into the library take turns: a call on another test
/// thread would otherwise show up in (or race with) the leak count.
static PORT: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_vesper_library_is_the_build() {
    assert_eq!(IMPLEMENTATION, "vesper");
}

#[test]
fn replica_recovery_keeps_votes_and_discards_volatile_progress() {
    let _port = PORT.lock().unwrap_or_else(|e| e.into_inner());
    let before = port_live_allocations();
    let state = PersistentState {
        term: 5,
        voted_for: Some(2),
        log: vec![Entry { term: 4, cmd: 7 }, Entry { term: 5, cmd: 9 }],
        ..PersistentState::default()
    };
    assert!(Replica::recover(3, 3, 1, &state).is_err());
    assert!(Replica::recover(3, 0, 3, &state).is_err());
    let mut node = Replica::recover(3, 0, 1, &state).unwrap();
    assert_eq!(node.committed(), 1);
    assert!(node.campaign(state.term).is_none());
    let competing = VoteReq {
        term: state.term,
        candidate: 1,
        last_log_index: 2,
        last_log_term: 5,
    };
    assert_eq!(node.vote(&competing.encode()), Ok((state.term, false)));
    assert!(node.vote(&[]).is_err());
    assert!(node.append(&[]).is_err());
    assert_eq!(node.persistent(), state);
    drop(node);
    assert_eq!(port_live_allocations(), before);
}

#[test]
fn replica_rejects_an_ack_relayed_under_the_wrong_identity() {
    let _port = PORT.lock().unwrap_or_else(|e| e.into_inner());
    let before = port_live_allocations();
    let state = PersistentState::default();
    let mut leader = Replica::recover(3, 0, 0, &state).unwrap();
    let mut follower = Replica::recover(3, 1, 0, &state).unwrap();
    let frame = leader.campaign(1).unwrap();
    assert_eq!(follower.vote(&frame), Ok((1, true)));
    assert!(leader.elect(2, 0));
    leader.propose(42);
    assert!(leader.prepare(0).is_none());
    assert!(leader.prepare(3).is_none());
    let (last, frame) = leader.prepare(1).unwrap();
    let ack = follower.append(&frame).unwrap();
    assert_eq!(leader.acknowledge(2, last, 1, &ack), Ok(false));
    assert_eq!(leader.committed(), 0);
    assert_eq!(leader.acknowledge(1, last, 2, &ack), Ok(true));
    assert_eq!(leader.committed(), 1);
    drop((leader, follower));
    assert_eq!(port_live_allocations(), before);
}

#[test]
fn ported_calls_free_their_allocations() {
    let _port = PORT.lock().unwrap_or_else(|e| e.into_inner());
    let src = "roles A, B, C; rec X { A -> B { Go(u64) { B -> C: Fwd(u64); continue X; } Stop() { B -> C: Done(); } } }";
    let before = port_live_allocations();
    for _ in 0..3 {
        let c = parse_choreography(src).unwrap();
        project_all(&c).unwrap();
        explore(&c, ExploreLimits::default()).unwrap();
        assert!(parse_choreography("roles A; A -> A: X();").is_err());
    }
    assert_eq!(port_live_allocations(), before);
}

#[test]
fn wide_descending_choice_sorts_in_n_log_n() {
    // 20,000 arms whose labels arrive in descending order: a quadratic
    // sort would take about 200 million swaps per endpoint.
    let _port = PORT.lock().unwrap_or_else(|e| e.into_inner());
    let n = 20_000;
    let mut src = String::from("roles A, B; A -> B {\n");
    for i in (0..n).rev() {
        src.push_str(&format!("L{i:05}() {{ }}\n"));
    }
    src.push('}');
    let c = parse_choreography(&src).unwrap();
    let t = std::time::Instant::now();
    let all = project_all(&c).unwrap();
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    for l in &all {
        let (vesper_chorus::LocalType::Select { branches, .. }
        | vesper_chorus::LocalType::Offer { branches, .. }) = l
        else {
            panic!("{l:?}");
        };
        assert_eq!(branches.len(), n);
        assert!(branches.windows(2).all(|w| w[0].label < w[1].label));
        assert_eq!(branches[0].label, "L00000");
    }
}
