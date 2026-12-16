# Chorus Warp transport coverage

`src/warpnet.rs` owns the Rust reference network. Its three integration
suites below still run against that network. The Vesper transport is an
opt-in dependency for Chorus simulations. `src/replog.rs` also uses
`WarpNet` for the replicated log. It already uses the Vesper consensus
kernel in `vesper/src/replog.ves`.

Use `//crates/vesper-chorus:warp_differential` for the Vesper peer driver.
The Rust harness supplies public PKI fixtures, valid golden bytes and
malformed input. The Vesper driver verifies protected datagrams, frame
ownership, remote status and monitor transitions. The rows below distinguish
coverage of a behavior from replay of the full Rust suite.

## warp_tls.rs

| Reference test | Vesper exercise | Remaining comparison |
| --- | --- | --- |
| every_link_is_a_mutually_authenticated_tls_connection | `four_hosts` runs all six mutually authenticated links on seeds 1–3, checks peer certificates, ALPN, cipher, loss, both directions on two links, event drops and stream retirement. `link_info` reports in client/server order. | Compare aggregated statistics. |
| untrusted_or_misnamed_hosts_fail_the_handshake | `enrollment_check` covers both untrusted roles, both name mismatches, an unknown root, expiry, a 300-step timeout, missing hosts or roots, malformed root DER and invalid DNS. It checks the failing pair, including (0, 2) after (0, 1) succeeded. The direct peer test also resumes after a partition. | Compare public error wrappers. |
| key_updates_under_session_traffic_keep_the_session | `live/src/rotation.ves` sends 40 records in each direction and rotates after item 10. | Compare the network-level counters. |
| connection_close_fails_sessions_on_both_hosts | `closure.ves` checks both close reasons, existing and fresh inboxes, sender failure, three faulted sessions, no open sessions and five records on a surviving link. | Compare public typed error wrappers. |

## warp_session.rs

| Reference test | Vesper exercise | Remaining comparison |
| --- | --- | --- |
| two_buyer_runs_on_threads_over_lossy_warp_streams | `buyers.ves` drives the three projected roles cooperatively with five directed streams. Seeds 1–3 check purchase, cancellation and exact-budget purchase, every payload and three clean closes. | Concurrent execution through the public typed API. |
| nary_choice_loop_over_lossy_warp | `kv.ves` runs the seed-7 loop with 60 Put/Get/Del operations, Stop, both role projections, 121 deliveries, two clean session closes and stream retirement. The oracle checks all 20 Get replies. | Compare public typed bindings. |
| fan_out_and_fan_in_replicate_slots_over_lossy_warp | `fanout.ves` broadcasts each of 40 slots to three followers, checks the persist actions and all acknowledgement payloads, then verifies 160 session closes and 240 streams and deliveries. It observes the same stream byte in distinct packet numbers after loss. | Compare public typed bindings. |
| bind_rejects_wrong_nary_and_fan_out_types | `bindings.ves` constructs seven incompatible local types and one reordered branch set. Only the reordered set opens a session, which the test counts as one leak. | Compare the public typestate wrappers. |
| abandoned_peer_is_observed_over_warp | `kv.ves` stages Get(1) and abandons the client on seed 5. The server reads the request, replies Value(0) and observes sender loss on the next offer. The auditor counts two sessions, one leak and one fault. Both streams retire. | Threaded session error propagation. |
| unanswered_receive_times_out | `monitored::receive` reports timeout after the 50-step wait budget and records one fault. The test receives two other sessions' queued records in reverse order and checks stream retirement. | Compare public typed error wrappers. |
| frames_are_bound_to_the_sending_host | `placement.ves` sends Get(0) from hosts 2 and 0 on separate three-host meshes. The first receive times out and faults one session. The second advances the parsed KV monitor and counts the deliberately dropped server role. | Compare public error wrappers. |
| malformed_and_off_protocol_stream_bytes_are_typed_errors | `invalid.ves` compares the five malformed records, wrong projection and short u64 on seeds 100–106. A bad header frees its receiver slot, counts once and leaves the same session able to receive Get. | Compare public error wrappers. |
| config_is_validated | Frame sizes, rates, step size, node count, placement, stream quotas, XDP geometry and address families are checked. | Compare public configuration error wrappers. |

## replog_warp.rs

The Vesper fixture enrolls 3, 5 and 7 hosts using separate public test
credentials and checks both certificates on each of the 3, 10 and 21
mutually authenticated links. It verifies the mesh settles after setup.

The three reference scenarios run through `replica::replicate` or its
configuration check. They compare outcomes. Packet schedules and public
API wrappers still need comparison with the compatibility transport.

| Reference test | Vesper exercise |
| --- | --- |
| replicated_log_converges_over_lossy_partitioned_warp_links | Seeds 1–6 run on 5, 5, 3, 7, 5 and 3 hosts. Each checks leadership, commitment, convergence, session fault counts, complete stream retirement and zero event drops. Together they exercise partition faults, rejection, packet loss and STREAM retransmission. |
| replicated_log_is_deterministic_per_seed | Two five-host runs on seed 42 have identical summaries, including counters. Seed 43 changes the log digest. |
| replicated_log_rejects_bad_configuration | Reject two hosts, eight hosts and an empty batch. Accept five hosts with 32 entries per batch. |

Keep the compatibility transport as the default until every comparison and
the applicable zero-difference gate pass.
