//! Benchmarks for the matching engine.
//!
//! Run with: `cargo bench`
//!
//! Key things these measure:
//! - **Cache-friendly book ops**: the sorted-Vec design keeps price levels
//!   contiguous in memory. Insertion and matching should show consistent
//!   throughput even as the book grows, because the working set fits in L1/L2.
//! - **P95 latency**: collected via manual timing loops and reported alongside
//!   criterion throughput numbers.
//! - **MPSC overhead**: concurrent submit vs direct `Engine::submit`.

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use std::time::Instant;

use perp_ob::*;

// ═══════════════════════════════════════════════════════════════════════════
// Helpers
// ═══════════════════════════════════════════════════════════════════════════

/// Build a book with `n_levels` price levels on each side,
/// `orders_per_level` orders per level.
fn seeded_engine(n_levels: u64, orders_per_level: u64) -> Engine {
    let mut engine = Engine::new();
    for level in 0..n_levels {
        let bid_price = 10_000 - level;
        let ask_price = 10_001 + level;
        for _ in 0..orders_per_level {
            engine.submit(Command::PlaceOrder {
                client_order_id: 0,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(bid_price),
                qty: 10,
            });
            engine.submit(Command::PlaceOrder {
                client_order_id: 0,
                side: Side::Sell,
                order_type: OrderType::Limit,
                price: Some(ask_price),
                qty: 10,
            });
        }
    }
    engine
}

/// Compute percentiles from a sorted slice of durations (in nanoseconds).
fn percentiles(sorted_ns: &[u64]) -> (u64, u64, u64) {
    let len = sorted_ns.len();
    let p50 = sorted_ns[len / 2];
    let p95 = sorted_ns[len * 95 / 100];
    let p99 = sorted_ns[len * 99 / 100];
    (p50, p95, p99)
}

// ═══════════════════════════════════════════════════════════════════════════
// 1. Limit order insertion (resting, no match)
// ═══════════════════════════════════════════════════════════════════════════

fn bench_limit_insert(c: &mut Criterion) {
    let mut group = c.benchmark_group("limit_insert");

    for n_levels in [10, 50, 200] {
        group.bench_with_input(
            BenchmarkId::new("levels", n_levels),
            &n_levels,
            |b, &n_levels| {
                b.iter_custom(|iters| {
                    let mut engine = seeded_engine(n_levels, 5);
                    let start = Instant::now();
                    for i in 0..iters {
                        // Insert far from BBO so no matching occurs.
                        let price = 5000 - (i % 100);
                        black_box(engine.submit(Command::PlaceOrder {
                            client_order_id: 0,
                            side: Side::Buy,
                            order_type: OrderType::Limit,
                            price: Some(price),
                            qty: 1,
                        }));
                    }
                    start.elapsed()
                });
            },
        );
    }
    group.finish();
}

// ═══════════════════════════════════════════════════════════════════════════
// 2. Matching / fill throughput
// ═══════════════════════════════════════════════════════════════════════════

fn bench_matching(c: &mut Criterion) {
    let mut group = c.benchmark_group("matching");

    // Each iteration: seed one ask, then send a buy that fills it.
    group.bench_function("single_fill", |b| {
        b.iter_custom(|iters| {
            let mut engine = Engine::new();
            let start = Instant::now();
            for _ in 0..iters {
                engine.submit(Command::PlaceOrder {
                    client_order_id: 0,
                    side: Side::Sell,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 1,
                });
                black_box(engine.submit(Command::PlaceOrder {
                    client_order_id: 0,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 1,
                }));
            }
            start.elapsed()
        });
    });

    // Market order sweeping 5 levels.
    group.bench_function("sweep_5_levels", |b| {
        b.iter_custom(|iters| {
            let mut engine = seeded_engine(5, 1);
            let start = Instant::now();
            for _ in 0..iters {
                // Replenish the ask side.
                for lvl in 0..5 {
                    engine.submit(Command::PlaceOrder {
                        client_order_id: 0,
                        side: Side::Sell,
                        order_type: OrderType::Limit,
                        price: Some(10_001 + lvl),
                        qty: 10,
                    });
                }
                // Market buy sweeps all 5 levels.
                black_box(engine.submit(Command::PlaceOrder {
                    client_order_id: 0,
                    side: Side::Buy,
                    order_type: OrderType::Market,
                    price: None,
                    qty: 50,
                }));
            }
            start.elapsed()
        });
    });

    group.finish();
}

// ═══════════════════════════════════════════════════════════════════════════
// 3. Cancel throughput
// ═══════════════════════════════════════════════════════════════════════════

fn bench_cancel(c: &mut Criterion) {
    c.bench_function("cancel", |b| {
        b.iter_custom(|iters| {
            let mut engine = Engine::new();
            // Pre-insert orders to cancel.
            let mut ids = Vec::with_capacity(iters as usize);
            for _ in 0..iters {
                let reports = engine.submit(Command::PlaceOrder {
                    client_order_id: 0,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 1,
                });
                if let ExecutionReport::Accepted { order_id, .. } = &reports[0] {
                    ids.push(*order_id);
                }
            }
            let start = Instant::now();
            for id in ids {
                black_box(engine.submit(Command::CancelOrder { order_id: id }));
            }
            start.elapsed()
        });
    });
}

// ═══════════════════════════════════════════════════════════════════════════
// 4. Book depth scaling — shows cache-friendliness
// ═══════════════════════════════════════════════════════════════════════════

fn bench_book_depth(c: &mut Criterion) {
    let mut group = c.benchmark_group("book_depth");

    for depth in [10, 100, 500, 1000] {
        group.bench_with_input(
            BenchmarkId::new("insert_at_bbo", depth),
            &depth,
            |b, &depth| {
                b.iter_custom(|iters| {
                    let mut engine = seeded_engine(depth, 1);
                    // Insert at best bid price — binary search traverses the
                    // full sorted Vec. With contiguous memory the CPU prefetcher
                    // handles this; a tree would chase pointers.
                    let best = 10_000;
                    let start = Instant::now();
                    for _ in 0..iters {
                        black_box(engine.submit(Command::PlaceOrder {
                            client_order_id: 0,
                            side: Side::Buy,
                            order_type: OrderType::Limit,
                            price: Some(best),
                            qty: 1,
                        }));
                    }
                    start.elapsed()
                });
            },
        );
    }

    group.finish();
}

// ═══════════════════════════════════════════════════════════════════════════
// 5. MPSC concurrent throughput
// ═══════════════════════════════════════════════════════════════════════════

fn bench_mpsc(c: &mut Criterion) {
    let mut group = c.benchmark_group("mpsc");

    // Single producer through EngineHandle (measures channel overhead).
    group.bench_function("single_producer", |b| {
        let handle = spawn_engine();
        b.iter(|| {
            black_box(
                handle
                    .submit(Command::PlaceOrder {
                        client_order_id: 0,
                        side: Side::Buy,
                        order_type: OrderType::Limit,
                        price: Some(9_000),
                        qty: 1,
                    })
                    .unwrap(),
            );
        });
    });

    // 4 producers contending.
    group.bench_function("4_producers", |b| {
        use std::sync::{Arc, Barrier};
        use std::thread;

        b.iter_custom(|iters| {
            let handle = spawn_engine();
            let barrier = Arc::new(Barrier::new(5)); // 4 producers + main
            let per_thread = iters / 4;

            let threads: Vec<_> = (0..4)
                .map(|_| {
                    let h = handle.clone();
                    let bar = Arc::clone(&barrier);
                    thread::spawn(move || {
                        bar.wait();
                        for _ in 0..per_thread {
                            black_box(
                                h.submit(Command::PlaceOrder {
                                    client_order_id: 0,
                                    side: Side::Buy,
                                    order_type: OrderType::Limit,
                                    price: Some(9_000),
                                    qty: 1,
                                })
                                .unwrap(),
                            );
                        }
                    })
                })
                .collect();

            barrier.wait();
            let start = Instant::now();
            // Wait for all producers to finish.
            for t in threads {
                t.join().unwrap();
            }
            let elapsed = start.elapsed();
            drop(handle);
            elapsed
        });
    });

    group.finish();
}

// ═══════════════════════════════════════════════════════════════════════════
// 6. P50 / P95 / P99 latency report
// ═══════════════════════════════════════════════════════════════════════════

fn bench_latency_percentiles(c: &mut Criterion) {
    let n = 10_000;

    // ── Limit insert latency ─────────────────────────────────────────
    {
        let mut engine = seeded_engine(50, 5);
        let mut timings = Vec::with_capacity(n);
        for i in 0..n {
            let price = 5000 - (i as u64 % 100);
            let t0 = Instant::now();
            black_box(engine.submit(Command::PlaceOrder {
                client_order_id: 0,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(price),
                qty: 1,
            }));
            timings.push(t0.elapsed().as_nanos() as u64);
        }
        timings.sort();
        let (p50, p95, p99) = percentiles(&timings);
        // Report via a dummy benchmark so it shows in output.
        c.bench_function("latency_insert_p50_p95_p99_ns", |b| {
            b.iter(|| {
                // Just report the numbers — the real measurement is above.
                black_box((p50, p95, p99))
            });
        });
        eprintln!(
            "\n  [latency: limit_insert] n={n}  p50={p50}ns  p95={p95}ns  p99={p99}ns"
        );
    }

    // ── Single fill latency ──────────────────────────────────────────
    {
        let mut engine = Engine::new();
        let mut timings = Vec::with_capacity(n);
        for _ in 0..n {
            engine.submit(Command::PlaceOrder {
                client_order_id: 0,
                side: Side::Sell,
                order_type: OrderType::Limit,
                price: Some(10_000),
                qty: 1,
            });
            let t0 = Instant::now();
            black_box(engine.submit(Command::PlaceOrder {
                client_order_id: 0,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(10_000),
                qty: 1,
            }));
            timings.push(t0.elapsed().as_nanos() as u64);
        }
        timings.sort();
        let (p50, p95, p99) = percentiles(&timings);
        c.bench_function("latency_fill_p50_p95_p99_ns", |b| {
            b.iter(|| black_box((p50, p95, p99)));
        });
        eprintln!(
            "  [latency: single_fill]  n={n}  p50={p50}ns  p95={p95}ns  p99={p99}ns"
        );
    }

    // ── Cancel latency ───────────────────────────────────────────────
    {
        let mut engine = Engine::new();
        let mut ids = Vec::with_capacity(n);
        for _ in 0..n {
            let r = engine.submit(Command::PlaceOrder {
                client_order_id: 0,
                side: Side::Buy,
                order_type: OrderType::Limit,
                price: Some(10_000),
                qty: 1,
            });
            if let ExecutionReport::Accepted { order_id, .. } = &r[0] {
                ids.push(*order_id);
            }
        }
        let mut timings = Vec::with_capacity(n);
        for id in ids {
            let t0 = Instant::now();
            black_box(engine.submit(Command::CancelOrder { order_id: id }));
            timings.push(t0.elapsed().as_nanos() as u64);
        }
        timings.sort();
        let (p50, p95, p99) = percentiles(&timings);
        c.bench_function("latency_cancel_p50_p95_p99_ns", |b| {
            b.iter(|| black_box((p50, p95, p99)));
        });
        eprintln!(
            "  [latency: cancel]       n={n}  p50={p50}ns  p95={p95}ns  p99={p99}ns"
        );
    }

    // ── MPSC round-trip latency ──────────────────────────────────────
    {
        let handle = spawn_engine();
        let mut timings = Vec::with_capacity(n);
        for _ in 0..n {
            let t0 = Instant::now();
            black_box(
                handle
                    .submit(Command::PlaceOrder {
                        client_order_id: 0,
                        side: Side::Buy,
                        order_type: OrderType::Limit,
                        price: Some(9_000),
                        qty: 1,
                    })
                    .unwrap(),
            );
            timings.push(t0.elapsed().as_nanos() as u64);
        }
        timings.sort();
        let (p50, p95, p99) = percentiles(&timings);
        c.bench_function("latency_mpsc_roundtrip_p50_p95_p99_ns", |b| {
            b.iter(|| black_box((p50, p95, p99)));
        });
        eprintln!(
            "  [latency: mpsc_rt]      n={n}  p50={p50}ns  p95={p95}ns  p99={p99}ns\n"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════════════

criterion_group!(
    benches,
    bench_limit_insert,
    bench_matching,
    bench_cancel,
    bench_book_depth,
    bench_mpsc,
    bench_latency_percentiles,
);
criterion_main!(benches);
