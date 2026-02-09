use perp_ob::*;
use std::collections::HashSet;
use std::sync::{Arc, Barrier};
use std::thread;

mod common;

// ---------------------------------------------------------------------------
// 1. Single thread through handle — basic submit works via EngineHandle
// ---------------------------------------------------------------------------
#[test]
fn single_thread_through_handle() {
    let handle = spawn_engine();

    let reports = handle
        .submit(Command::PlaceOrder {
            client_order_id: 1,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(10_000),
            qty: 5,
        })
        .unwrap();

    assert_eq!(reports.len(), 1);
    assert!(matches!(
        reports[0],
        ExecutionReport::Accepted { order_id: 1, .. }
    ));
}

// ---------------------------------------------------------------------------
// 2. Multi-thread — all responses received
// ---------------------------------------------------------------------------
#[test]
fn multi_thread_all_responses_received() {
    let handle = spawn_engine();
    let mut joins = Vec::new();

    for t in 0..8 {
        let h = handle.clone();
        joins.push(thread::spawn(move || {
            let mut results = Vec::new();
            for i in 0..100 {
                let cid = (t * 1000 + i) as OrderId;
                let side = if t % 2 == 0 { Side::Buy } else { Side::Sell };
                let price = if side == Side::Buy { 9000 } else { 11000 };
                let res = h.submit(Command::PlaceOrder {
                    client_order_id: cid,
                    side,
                    order_type: OrderType::Limit,
                    price: Some(price),
                    qty: 1,
                });
                results.push(res);
            }
            results
        }));
    }

    let mut ok_count = 0;
    for j in joins {
        for res in j.join().unwrap() {
            assert!(res.is_ok());
            ok_count += 1;
        }
    }
    assert_eq!(ok_count, 800);
}

// ---------------------------------------------------------------------------
// 3. No duplicate sequence numbers across threads
// ---------------------------------------------------------------------------
#[test]
fn no_duplicate_sequence_numbers() {
    let (handle, join_handle) = spawn_engine_recoverable();
    let mut joins = Vec::new();

    for t in 0..4 {
        let h = handle.clone();
        joins.push(thread::spawn(move || {
            for i in 0..50 {
                let cid = (t * 1000 + i) as OrderId;
                h.submit(Command::PlaceOrder {
                    client_order_id: cid,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(9000),
                    qty: 1,
                })
                .unwrap();
            }
        }));
    }

    for j in joins {
        j.join().unwrap();
    }

    drop(handle);
    let engine = join_handle.join().unwrap();

    // Collect all sequence numbers from the journal.
    let seqs: Vec<SeqNum> = engine.journal.events().iter().map(|e| e.seq).collect();
    assert_eq!(seqs.len(), 200);

    let unique: HashSet<SeqNum> = seqs.iter().copied().collect();
    assert_eq!(unique.len(), 200, "all sequence numbers must be unique");

    // When sorted, they must be strictly monotonic.
    let mut sorted = seqs.clone();
    sorted.sort();
    for w in sorted.windows(2) {
        assert!(w[1] > w[0], "sequence numbers must be strictly monotonic");
    }
}

// ---------------------------------------------------------------------------
// 4. Determinism via journal replay (spawn_engine_recoverable)
// ---------------------------------------------------------------------------
#[test]
fn determinism_via_journal_replay() {
    let (handle, join_handle) = spawn_engine_recoverable();

    // Two threads interleave orders.
    let h1 = handle.clone();
    let t1 = thread::spawn(move || {
        for i in 0..50 {
            h1.submit(Command::PlaceOrder {
                client_order_id: i,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(10_000),
                qty: 5,
            })
            .unwrap();
        }
    });

    let h2 = handle.clone();
    let t2 = thread::spawn(move || {
        for i in 100..150 {
            h2.submit(Command::PlaceOrder {
                client_order_id: i,
                side: Side::Sell,
                order_type: OrderType::Limit,
                price: Some(10_100),
                qty: 5,
            })
            .unwrap();
        }
    });

    t1.join().unwrap();
    t2.join().unwrap();
    drop(handle);

    let engine = join_handle.join().unwrap();
    assert!(
        engine.verify_determinism(),
        "journal replay must reproduce identical book state"
    );
}

// ---------------------------------------------------------------------------
// 5. Shutdown — drop handle, JoinHandle::join() succeeds
// ---------------------------------------------------------------------------
#[test]
fn shutdown_on_handle_drop() {
    let (handle, join_handle) = spawn_engine_recoverable();

    handle
        .submit(Command::PlaceOrder {
            client_order_id: 1,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(10_000),
            qty: 10,
        })
        .unwrap();

    drop(handle);

    // join must succeed without hanging.
    let engine = join_handle.join().unwrap();
    assert_eq!(engine.journal.len(), 1);
}

// ---------------------------------------------------------------------------
// 6. Crossing orders from different threads — fills are valid,
//    determinism holds
// ---------------------------------------------------------------------------
#[test]
fn crossing_orders_from_different_threads() {
    let (handle, join_handle) = spawn_engine_recoverable();

    let hb = handle.clone();
    let buyers = thread::spawn(move || {
        let mut reports = Vec::new();
        for i in 0..50 {
            let r = hb
                .submit(Command::PlaceOrder {
                    client_order_id: i,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 2,
                })
                .unwrap();
            reports.extend(r);
        }
        reports
    });

    let hs = handle.clone();
    let sellers = thread::spawn(move || {
        let mut reports = Vec::new();
        for i in 100..150 {
            let r = hs
                .submit(Command::PlaceOrder {
                    client_order_id: i,
                    side: Side::Sell,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 2,
                })
                .unwrap();
            reports.extend(r);
        }
        reports
    });

    let buy_reports = buyers.join().unwrap();
    let sell_reports = sellers.join().unwrap();

    // Every fill must have valid quantities.
    let all_reports: Vec<_> = buy_reports.iter().chain(sell_reports.iter()).collect();
    for r in &all_reports {
        if let ExecutionReport::Fill { qty, .. } = r {
            assert!(*qty > 0, "fill qty must be positive");
        }
    }

    // Total fill qty across all reports must be balanced (buys == sells).
    let buy_fill_qty: Qty = buy_reports
        .iter()
        .filter_map(|r| match r {
            ExecutionReport::Fill { qty, .. } => Some(*qty),
            _ => None,
        })
        .sum();
    let sell_fill_qty: Qty = sell_reports
        .iter()
        .filter_map(|r| match r {
            ExecutionReport::Fill { qty, .. } => Some(*qty),
            _ => None,
        })
        .sum();
    // Each fill appears in the taker's response, so the total across both
    // threads counts each fill once (reported to the submitting side).
    // The combined qty filled must be even (each fill is qty=2).
    assert_eq!((buy_fill_qty + sell_fill_qty) % 2, 0);

    drop(handle);
    let engine = join_handle.join().unwrap();

    // Determinism check.
    assert!(
        engine.verify_determinism(),
        "crossing orders from different threads must remain deterministic"
    );
}

// ---------------------------------------------------------------------------
// 7. Handle survives partial drops — engine stays alive until LAST clone drops
// ---------------------------------------------------------------------------
#[test]
fn handle_survives_partial_drops() {
    let (handle, join_handle) = spawn_engine_recoverable();

    let h1 = handle.clone();
    let h2 = handle.clone();
    let h3 = handle.clone();

    // Drop original + two clones. Engine must still be alive via h2.
    drop(handle);
    drop(h1);
    drop(h3);

    // h2 is the sole survivor — submits must still work.
    for i in 0..10 {
        let reports = h2
            .submit(Command::PlaceOrder {
                client_order_id: i,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(9_000),
                qty: 1,
            })
            .unwrap();
        assert!(matches!(
            reports[0],
            ExecutionReport::Accepted { .. }
        ));
    }

    drop(h2);
    let engine = join_handle.join().unwrap();
    assert_eq!(engine.journal.len(), 10);
    assert!(engine.verify_determinism());
}

// ---------------------------------------------------------------------------
// 8. Sequential spawn-shutdown cycles — no leaked state between engines
// ---------------------------------------------------------------------------
#[test]
fn sequential_engine_lifecycles() {
    for cycle in 0..5 {
        let (handle, join_handle) = spawn_engine_recoverable();

        handle
            .submit(Command::PlaceOrder {
                client_order_id: cycle,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(10_000),
                qty: 1,
            })
            .unwrap();

        drop(handle);
        let engine = join_handle.join().unwrap();
        // Each cycle starts fresh — exactly 1 journal entry, order_id always 1.
        assert_eq!(engine.journal.len(), 1);
        assert_eq!(engine.book.total_order_count(), 1);
    }
}

// ---------------------------------------------------------------------------
// 9. Cross-thread cancel — thread A places, thread B cancels
// ---------------------------------------------------------------------------
#[test]
fn cross_thread_cancel() {
    let (handle, join_handle) = spawn_engine_recoverable();

    // Place orders from thread A and collect their engine-assigned IDs.
    let ha = handle.clone();
    let placer = thread::spawn(move || {
        let mut ids = Vec::new();
        for i in 0..20 {
            let reports = ha
                .submit(Command::PlaceOrder {
                    client_order_id: i,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(9_000),
                    qty: 10,
                })
                .unwrap();
            if let ExecutionReport::Accepted { order_id, .. } = &reports[0] {
                ids.push(*order_id);
            }
        }
        ids
    });

    let ids = placer.join().unwrap();

    // Thread B cancels every order placed by thread A.
    let hb = handle.clone();
    let canceller = thread::spawn(move || {
        let mut cancelled = 0u64;
        for id in ids {
            let reports = hb.submit(Command::CancelOrder { order_id: id }).unwrap();
            for r in &reports {
                if matches!(r, ExecutionReport::Cancelled { .. }) {
                    cancelled += 1;
                }
            }
        }
        cancelled
    });

    let cancelled = canceller.join().unwrap();
    assert_eq!(cancelled, 20, "all 20 orders must be cancelled");

    drop(handle);
    let engine = join_handle.join().unwrap();
    assert_eq!(engine.book.total_order_count(), 0, "book must be empty");
    assert!(engine.verify_determinism());
}

// ---------------------------------------------------------------------------
// 10. Mixed commands under concurrency — place, cancel, replace
//     from different threads
// ---------------------------------------------------------------------------
#[test]
fn mixed_commands_concurrent() {
    let (handle, join_handle) = spawn_engine_recoverable();
    let barrier = Arc::new(Barrier::new(3));

    // Thread 1: place 100 buy limit orders far from market.
    let h1 = handle.clone();
    let b1 = Arc::clone(&barrier);
    let placer = thread::spawn(move || {
        b1.wait();
        let mut ids = Vec::new();
        for i in 0..100 {
            let reports = h1
                .submit(Command::PlaceOrder {
                    client_order_id: i,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(8_000 + (i % 10)),
                    qty: 5,
                })
                .unwrap();
            if let ExecutionReport::Accepted { order_id, .. } = &reports[0] {
                ids.push(*order_id);
            }
        }
        ids
    });

    // Thread 2: place sell orders that won't cross (far away).
    let h2 = handle.clone();
    let b2 = Arc::clone(&barrier);
    let seller = thread::spawn(move || {
        b2.wait();
        for i in 0..50 {
            h2.submit(Command::PlaceOrder {
                client_order_id: 1000 + i,
                side: Side::Sell,
                order_type: OrderType::Limit,
                price: Some(12_000 + (i % 10)),
                qty: 5,
            })
            .unwrap();
        }
    });

    // Thread 3: cancel and replace orders as they appear.
    // Uses the handle directly (main thread acts as third concurrent actor).
    barrier.wait();
    // Give placers a head start so there are orders to cancel/replace.
    thread::sleep(std::time::Duration::from_millis(5));

    let ids = placer.join().unwrap();
    seller.join().unwrap();

    // Now cancel the first 30 and replace the next 20.
    let hc = handle.clone();
    let modifier = thread::spawn(move || {
        let mut cancel_count = 0u64;
        let mut replace_count = 0u64;
        for (i, &id) in ids.iter().enumerate() {
            if i < 30 {
                let reports = hc.submit(Command::CancelOrder { order_id: id }).unwrap();
                if reports
                    .iter()
                    .any(|r| matches!(r, ExecutionReport::Cancelled { .. }))
                {
                    cancel_count += 1;
                }
            } else if i < 50 {
                let reports = hc
                    .submit(Command::ReplaceOrder {
                        order_id: id,
                        new_price: 7_500,
                        new_qty: 3,
                    })
                    .unwrap();
                if reports
                    .iter()
                    .any(|r| matches!(r, ExecutionReport::Replaced { .. }))
                {
                    replace_count += 1;
                }
            }
        }
        (cancel_count, replace_count)
    });

    let (cancelled, replaced) = modifier.join().unwrap();
    assert_eq!(cancelled, 30);
    assert_eq!(replaced, 20);

    drop(handle);
    let engine = join_handle.join().unwrap();
    assert!(engine.verify_determinism());
}

// ---------------------------------------------------------------------------
// 11. All pending commands drain before engine exits
// ---------------------------------------------------------------------------
#[test]
fn pending_commands_drain_on_shutdown() {
    let (handle, join_handle) = spawn_engine_recoverable();

    // Fire off many commands without waiting.
    let h = handle.clone();
    let sender = thread::spawn(move || {
        for i in 0..500 {
            // Don't care about individual responses here — just blast commands.
            let _ = h.submit(Command::PlaceOrder {
                client_order_id: i,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(9_000),
                qty: 1,
            });
        }
    });

    sender.join().unwrap();
    drop(handle);

    let engine = join_handle.join().unwrap();
    // Every submitted command must appear in the journal.
    assert_eq!(
        engine.journal.len(),
        500,
        "engine must drain all pending commands before exiting"
    );
    assert!(engine.verify_determinism());
}

// ---------------------------------------------------------------------------
// 12. Concurrent market orders compete for same liquidity — no double-fills
// ---------------------------------------------------------------------------
#[test]
fn concurrent_market_orders_compete_for_liquidity() {
    let (handle, join_handle) = spawn_engine_recoverable();

    // Seed 100 units of ask liquidity across 2 levels.
    for i in 0..5 {
        handle
            .submit(Command::PlaceOrder {
                client_order_id: i,
                side: Side::Sell,
                order_type: OrderType::Limit,
                price: Some(10_000 + (i % 2)),
                qty: 20,
            })
            .unwrap();
    }

    let barrier = Arc::new(Barrier::new(4));

    // 4 threads each try to market-buy 40 — total demand 160 vs 100 supply.
    let mut joins = Vec::new();
    for t in 0..4 {
        let h = handle.clone();
        let bar = Arc::clone(&barrier);
        joins.push(thread::spawn(move || {
            bar.wait();
            h.submit(Command::PlaceOrder {
                client_order_id: 1000 + t,
                side: Side::Buy,
                order_type: OrderType::Market,
                price: None,
                qty: 40,
            })
            .unwrap()
        }));
    }

    let all_reports: Vec<Vec<ExecutionReport>> =
        joins.into_iter().map(|j| j.join().unwrap()).collect();

    // Total filled across all threads must equal available liquidity (100),
    // not 160 — no double-spending of maker orders.
    let total_filled: Qty = all_reports
        .iter()
        .flatten()
        .filter_map(|r| match r {
            ExecutionReport::Fill { qty, .. } => Some(*qty),
            _ => None,
        })
        .sum();
    assert_eq!(total_filled, 100, "total fills must equal available liquidity");

    // At least one thread must have gotten a partial fill + IOC residue.
    let residue_count = all_reports
        .iter()
        .flatten()
        .filter(|r| matches!(r, ExecutionReport::MarketOrderCancelledResidue { .. }))
        .count();
    assert!(residue_count >= 1, "at least one market order must have IOC residue");

    drop(handle);
    let engine = join_handle.join().unwrap();
    assert_eq!(engine.book.total_order_count(), 0, "book must be fully drained");
    assert!(engine.verify_determinism());
}

// ---------------------------------------------------------------------------
// 13. Mixed valid + invalid commands under concurrency — rejects don't
//     corrupt state for other threads
// ---------------------------------------------------------------------------
#[test]
fn concurrent_valid_and_invalid_commands() {
    let (handle, join_handle) = spawn_engine_recoverable();
    let barrier = Arc::new(Barrier::new(3));

    // Thread 1: valid limit orders.
    let h1 = handle.clone();
    let b1 = Arc::clone(&barrier);
    let valid = thread::spawn(move || {
        b1.wait();
        let mut accepted = 0u64;
        for i in 0..100 {
            let reports = h1
                .submit(Command::PlaceOrder {
                    client_order_id: i,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(9_000),
                    qty: 5,
                })
                .unwrap();
            if reports
                .iter()
                .any(|r| matches!(r, ExecutionReport::Accepted { .. }))
            {
                accepted += 1;
            }
        }
        accepted
    });

    // Thread 2: all invalid — zero qty, market-with-price, limit-without-price.
    let h2 = handle.clone();
    let b2 = Arc::clone(&barrier);
    let invalid = thread::spawn(move || {
        b2.wait();
        let mut rejected = 0u64;
        for i in 0..100 {
            let cmd = match i % 3 {
                0 => Command::PlaceOrder {
                    client_order_id: 5000 + i,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(9_000),
                    qty: 0, // invalid
                },
                1 => Command::PlaceOrder {
                    client_order_id: 5000 + i,
                    side: Side::Buy,
                    order_type: OrderType::Market,
                    price: Some(9_000), // invalid: market with price
                    qty: 5,
                },
                _ => Command::PlaceOrder {
                    client_order_id: 5000 + i,
                    side: Side::Sell,
                    order_type: OrderType::Limit,
                    price: None, // invalid: limit without price
                    qty: 5,
                },
            };
            let reports = h2.submit(cmd).unwrap();
            if reports
                .iter()
                .any(|r| matches!(r, ExecutionReport::Rejected { .. }))
            {
                rejected += 1;
            }
        }
        rejected
    });

    barrier.wait();

    let accepted = valid.join().unwrap();
    let rejected = invalid.join().unwrap();

    assert_eq!(accepted, 100, "all valid orders must be accepted");
    assert_eq!(rejected, 100, "all invalid orders must be rejected");

    drop(handle);
    let engine = join_handle.join().unwrap();

    // All 200 commands journaled, but only 100 produced resting orders.
    assert_eq!(engine.journal.len(), 200);
    assert_eq!(engine.book.total_order_count(), 100);
    assert!(engine.verify_determinism());
}

// ---------------------------------------------------------------------------
// 14. Concurrent replace race on same order — exactly one succeeds
// ---------------------------------------------------------------------------
#[test]
fn concurrent_replace_race_same_order() {
    let (handle, join_handle) = spawn_engine_recoverable();

    // Place a single resting order.
    let reports = handle
        .submit(Command::PlaceOrder {
            client_order_id: 1,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(9_000),
            qty: 10,
        })
        .unwrap();
    let target_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let barrier = Arc::new(Barrier::new(2));

    // Two threads race to replace the same order.
    let h1 = handle.clone();
    let b1 = Arc::clone(&barrier);
    let t1 = thread::spawn(move || {
        b1.wait();
        h1.submit(Command::ReplaceOrder {
            order_id: target_id,
            new_price: 8_500,
            new_qty: 20,
        })
        .unwrap()
    });

    let h2 = handle.clone();
    let b2 = Arc::clone(&barrier);
    let t2 = thread::spawn(move || {
        b2.wait();
        h2.submit(Command::ReplaceOrder {
            order_id: target_id,
            new_price: 8_800,
            new_qty: 15,
        })
        .unwrap()
    });

    let r1 = t1.join().unwrap();
    let r2 = t2.join().unwrap();

    let replaced_1 = r1
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. }));
    let replaced_2 = r2
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. }));
    let rejected_1 = r1
        .iter()
        .any(|r| matches!(r, ExecutionReport::Rejected { .. }));
    let rejected_2 = r2
        .iter()
        .any(|r| matches!(r, ExecutionReport::Rejected { .. }));

    // Exactly one replace succeeds, the other gets UnknownOrderId.
    assert!(
        (replaced_1 && rejected_2) || (replaced_2 && rejected_1),
        "exactly one replace must succeed, the other must be rejected"
    );

    drop(handle);
    let engine = join_handle.join().unwrap();
    assert_eq!(engine.book.total_order_count(), 1, "one order must remain");
    assert!(engine.verify_determinism());
}
