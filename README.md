# perp-ob

In-memory perpetual order book written in Rust.

Supports limit and market (IOC) orders with FIFO price-time priority matching,
cancel/replace, and deterministic replay via an append-only event journal.

## Build & run

```
cargo build
cargo run          # runs the demo scenario in src/main.rs
```

## Tests

```
cargo test
```

55 tests across three files:

- `tests/matching_tests.rs` — core matching, FIFO, cancels, replaces, validation
- `tests/edge_cases.rs` — boundary conditions, invariants, liquidity depletion
- `tests/replay_tests.rs` — determinism, journal replay, stress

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

## Design choices

- **`u64` fixed-point** for all prices and quantities — no `f64`, no rounding drift.
- **Sorted `Vec<PriceLevel>`** with binary search for level lookup — cache-friendly
  for the typical 10s–100s of active levels.
- **`VecDeque<Order>`** per level for O(1) FIFO drain.
- **`HashMap<OrderId, (Side, Price)>`** for O(1) cancel/replace lookup.
- **`debug_assert_invariants()`** runs after every state mutation in debug builds
  (zero cost in release).
