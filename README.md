# perp-ob

In-memory perpetual futures order book written in Rust.

Supports limit and market (IOC) orders with FIFO price-time priority matching,
cancel/replace, deterministic replay via an append-only event journal, and
concurrent multi-threaded intake via an MPSC channel layer.

See [`DESIGN.md`](DESIGN.md) for architecture, data-structure choices, and tradeoffs.

## Build & run

```
cargo build
cargo run          # runs the synchronous + concurrent demo in src/main.rs
```

## Tests

```
cargo test
```

69 tests across four files:

- `tests/matching_tests.rs` — core matching, FIFO, cancels, replaces, validation
- `tests/edge_cases.rs` — boundary conditions, invariants, liquidity depletion
- `tests/replay_tests.rs` — determinism, journal replay, stress
- `tests/concurrent_tests.rs` — MPSC intake, multi-thread correctness, shutdown, determinism under concurrency

## Benchmarks

```
cargo bench
```

Criterion benchmarks covering throughput and tail latency:

- **Limit insert** — resting order insertion at varying book depths (10–1000 levels), demonstrating cache-friendly scaling of the sorted `Vec` design.
- **Matching** — single fill and multi-level sweep throughput.
- **Cancel** — cancel throughput against a populated book.
- **Book depth scaling** — insert at BBO across 10/100/500/1000 levels. Sub-linear scaling confirms L1/L2 cache locality.
- **MPSC** — single-producer and 4-producer concurrent throughput through `EngineHandle`.
- **P50/P95/P99 latency** — per-operation latency percentiles for insert, fill, cancel, and MPSC round-trip.

## Architecture

```
Command  ──►  Engine  ──►  matching::apply()  ──►  ExecutionReport
                │                  │
                ▼                  ▼
             Journal          OrderBook
          (append-only)     (bids + asks)
```

`Engine` sequences each inbound `Command`, appends it to the `Journal`, and feeds
it to the pure `matching::apply()` function which mutates the `OrderBook` and
returns execution reports.

Replaying the journal from an empty book always produces identical state — this is
the determinism guarantee. `Engine::verify_determinism()` does exactly this check.

### Concurrent intake

Multiple threads submit commands through a clonable `EngineHandle`. An MPSC channel
serializes them to a dedicated engine thread, the matching engine stays
single-threaded with no lock contention on the hot path.

```
Thread A ──┐                        ┌── response via sync_channel(1)
Thread B ──┼─► mpsc::channel ──► Engine Thread
Thread C ──┘   (EngineRequest)      └── Engine::submit() (unchanged)
```

See `src/concurrent.rs` and the "Concurrent Intake (MPSC)" section in `DESIGN.md`.

## Design choices

- **`u64` fixed-point** for all prices and quantities — no `f64`, no rounding drift.
- **Sorted `Vec<PriceLevel>`** with binary search for level lookup — cache-friendly
  for the typical 10s–100s of active levels.
- **`VecDeque<Order>`** per level for O(1) FIFO drain.
- **`HashMap<OrderId, (Side, Price)>`** for O(1) cancel/replace lookup.
- **MPSC over `Arc<Mutex>`** — engine owns its state exclusively on one thread;
  callers never block on matching, only on the bounded response channel.
- **`debug_assert_invariants()`** runs after every state mutation in debug builds
  (zero cost in release).
- **std library only** — no external runtime dependencies.

## License

Licensed under the [MIT License](LICENSE). Copyright (c) 2026 Gilbert Joa.
