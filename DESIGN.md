# Design Document

## Overview

This is an in-memory perpetual order book that supports limit orders, market orders (IOC semantics), cancel, and cancel/replace. The matching engine is deterministic, replaying the same event journal from an empty book always produces identical state.

I chose Rust for this. The type system catches a large class of bugs at compile time, there's no GC to introduce latency jitter, and the borrow checker forces you to think carefully about ownership of mutable state, which is exactly what you want in a matching engine where a single stale reference can mean incorrect fills.

## Architecture

```
Command  ──►  Engine  ──►  matching::apply()  ──►  ExecutionReport
                │                  │
                ▼                  ▼
             Journal          OrderBook
          (append-only)     (bids + asks)
```

The system has four clear layers:

1. **Command** user intent. `PlaceOrder`, `CancelOrder`, `ReplaceOrder`. No sequencing yet.
2. **Engine** assigns a monotonic sequence number to each command, appends it to the journal, and passes it to the matching engine. This is the only entry point.
3. **matching::apply()** a pure function: `(book, event) → reports`. No I/O, no clock, no randomness. This is where all state transitions happen.
4. **Journal** append-only log of sequenced commands. The replay source.

The key insight is that `matching::apply` is a pure state machine. The Engine handles sequencing and journaling; the matching logic doesn't know or care about either. This separation means you can replay a journal by feeding events directly into `apply` without an Engine at all.

## Data Structure Choices

**Sorted `Vec<PriceLevel>` for bid/ask sides.** Bids sorted descending, asks sorted ascending, so `[0]` is always best price. Level lookup is binary search, O(log L) where L is the number of active price levels. I chose `Vec` over `BTreeMap` because for the typical 10s–100s of active levels, contiguous memory and cache locality outweigh the asymptotic advantage of a tree. Insertion and removal shift elements, which is O(L), but L is small in practice.

**`VecDeque<Order>` per price level.** Orders within a level are drained front-to-back (FIFO). `VecDeque` gives O(1) `pop_front`. Cancels in the middle of the queue are O(n) where n is the number of orders at that price, acceptable for an MVP, and the scan is over contiguous memory.

**`HashMap<OrderId, (Side, Price)>` for order index.** Cancel and replace need to find an order by ID without scanning the entire book. The index maps order ID to its location (side + price), then binary search finds the level. Total lookup: O(1) hash + O(log L) level find + O(n) scan within level. The HashMap is only point-accessed for lookups and removals, never iterated in any order-dependent path, so its nondeterministic iteration order doesn't affect matching determinism.

## Determinism

This was a core requirement. The guarantees come from:

- **`u64` for all prices and quantities.** No floating point anywhere. Floating point breaks determinism across platforms and compiler versions due to rounding, fused multiply-add, and x87 vs SSE differences. `u64` gives exact integer arithmetic with no surprises.
- **Pure matching function.** `matching::apply` has no access to clocks, random number generators, or I/O. Given the same `OrderBook` state and the same `SequencedEvent`, it always produces the same output.
- **Single monotonic sequence counter.** `OrderBook.next_seq` is the sole source of sequence numbers. The Journal doesn't have its own counter. During replay, `apply` syncs the counter with `book.next_seq = book.next_seq.max(event.seq + 1)` to stay consistent whether running live or replaying.
- **FIFO ordering.** Orders at the same price are matched in arrival order (by sequence number). No tie-breaking by order ID or any other field that could vary between runs.

The `Engine::verify_determinism()` method replays the entire journal from scratch and compares the resulting book to the live book. If they diverge, determinism is broken. This runs in the test suite.

## Tradeoffs

**Sorted Vec vs BTreeMap for levels.** BTreeMap would give O(log L) insert/remove without shifting, but at the cost of pointer chasing and cache misses. For a book with hundreds of levels (not millions), the sorted Vec wins on raw throughput. If we needed to support tens of thousands of active price levels, I'd switch to a BTreeMap.

**O(n) cancel within a price level.** Canceling an order in the middle of a `VecDeque` requires a linear scan. An alternative is a doubly-linked list with a HashMap of node pointers, giving O(1) cancel. I chose the simpler structure because (a) it's an MVP, (b) the scan is over contiguous memory, and (c) the expected number of orders per level is small. The tradeoff is explicit.

**Market orders as IOC.** Market orders fill what they can and the unfilled residual is immediately cancelled. They never rest on the book. This is the simplest reasonable semantic, a real system might support Fill-or-Kill (reject unless fully fillable) or other time-in-force variants.

**Replace = cancel + new order.** A replace always loses FIFO priority, even if only the quantity changes. This is the standard behavior on most exchanges. An alternative is to preserve priority when only reducing quantity, but that adds complexity and a different set of edge cases. I kept it simple and documented the behavior.

**Checked arithmetic everywhere.** All quantity mutations use `checked_sub().expect()`. This means a bug in fill logic will panic immediately with a clear message rather than silently wrapping around. In a production system you'd want these to return errors rather than panic, but for an in-memory demo, fail-fast is the right call.

**MPSC channel vs `Arc<Mutex<Engine>>` for concurrency.** A mutex would be simpler to implement, but every caller contends on the lock — and if matching takes variable time (e.g., a market order sweeping many levels), callers block each other unpredictably. The MPSC approach gives the engine exclusive ownership on its own thread. Callers block only on the bounded `sync_channel(1)` response, never on matching itself. The tradeoff: MPSC adds ~5 µs of channel overhead per round-trip vs. direct `Engine::submit()` at ~120 ns. For a system where correctness and predictable latency matter more than raw single-caller throughput, this is the right call.

**Synchronous `submit()` on `EngineHandle`.** The handle blocks until the engine responds. An async alternative (returning a `Future` or callback) would allow higher throughput under contention, but adds complexity and a runtime dependency. Since the engine processes commands in ~100–500 ns, the blocking window is small. If throughput became a bottleneck, switching to async would be the first optimization.

## Assumptions

- **Single market.** One order book, one instrument. No concept of symbols or markets.
- **Single-threaded matching.** The matching engine processes commands sequentially on one thread. Concurrent intake is supported via the MPSC layer (see below), but all matching happens single-threaded, no locks touch the hot path.
- **No persistence.** The journal lives in memory. A production system would write it to disk (or a replicated log) before acknowledging the command.
- **No authentication or authorization.** Any caller can cancel any order. In a real system, orders are tied to accounts.
- **Prices and quantities are opaque `u64` ticks.** The caller is responsible for converting between human-readable prices (e.g., $100.50) and tick values. The engine doesn't know the tick size or the number of decimals.
- **No self-trade prevention.** A single user can fill their own orders. Real exchanges typically prevent this.
- **Order IDs are engine-assigned.** The client provides a `client_order_id` for correlation, but the authoritative `order_id` comes from the engine. This avoids duplicate ID issues.

## Concurrent Intake (MPSC)

Multiple threads can submit commands concurrently through a clonable `EngineHandle`. Under the hood, this is a standard `mpsc::channel` feeding a single engine thread:

```
Thread A ──┐                        ┌── response via sync_channel(1)
Thread B ──┼─► mpsc::channel ──► Engine Thread
Thread C ──┘   (EngineRequest)      └── Engine::submit() (unchanged)
```

**Why MPSC instead of `Arc<Mutex<Engine>>`?** With a mutex, every caller contends on the lock, and if matching takes a variable amount of time (e.g., a market order sweeping many levels), callers block each other unpredictably. The MPSC approach gives the engine its own thread with exclusive ownership. Callers never block on matching, they only block on the bounded response channel. The engine never has to acquire a lock. This is the same pattern used by actor-based systems.

**Key design points:**

- `EngineHandle` wraps `mpsc::Sender<EngineRequest>` and is `Clone + Send`.
- Each `submit()` creates a `sync_channel(1)` for the response. The bounded capacity of 1 means the engine never blocks on the response send.
- `spawn_engine()` starts the engine thread and returns a handle. The engine loop runs `while let Ok(req) = rx.recv()` it exits naturally when all handles are dropped.
- `spawn_engine_recoverable()` also returns the `JoinHandle<Engine>`, so the caller can join the thread and recover the final engine state (journal + book). This enables determinism verification in tests.
- **No external dependencies.** The entire layer uses `std::sync::mpsc` and `std::thread`.
- **Zero changes to existing modules.** `Engine`, `matching`, `OrderBook`, and `Journal` are untouched.

## Performance

Benchmarks are run with `cargo bench` using Criterion. Key numbers (Apple Silicon, release build):

| Operation | Throughput | P50 | P95 | P99 |
|---|---|---|---|---|
| Single fill (match + clear) | ~120 ns | 42 ns | 84 ns | 84 ns |
| Limit insert (50 levels) | ~844 ns | 1.7 µs | 3.0 µs | 3.3 µs |
| Cancel | ~469 ns | 1.2 µs | 2.2 µs | 2.4 µs |
| MPSC round-trip | ~5.0 µs | 5.5 µs | 7.5 µs | 10.3 µs |

**Cache-friendly scaling.** Inserting at BBO with 10 levels takes ~549 ns; with 1000 levels, ~3.6 µs. That's 100x more levels for ~6.5x more time — sub-linear scaling that confirms the sorted `Vec` design keeps the working set in L1/L2 cache. A tree-based structure would show worse scaling due to pointer chasing.

**MPSC overhead.** The channel adds ~5 µs over direct `Engine::submit()`. This is the cost of thread synchronization (MPSC send + `sync_channel` response). Under 4-producer contention, per-operation cost drops to ~2.4 µs because the engine thread is kept saturated.

## Not Implemented

These are things I'd add before putting real money through this:

- **Persistence / WAL.** Write the journal to disk before returning execution reports. Without this, a crash loses all state.
- **Network layer.** TCP/WebSocket server, serialization (protobuf or FlatBuffers), connection management.
- **Risk checks.** Position limits, margin calculations, price bands, rate limiting.
- **Additional order types.** Fill-or-Kill, Good-Til-Cancelled with expiry, stop orders, post-only.
- **Self-trade prevention.** Tag orders with account IDs, skip fills where maker and taker are the same account.
- **Observability.** Metrics (fill rate, latency histograms, queue depths), structured logging, health checks.
- **Snapshot + truncation.** Periodically snapshot the book state so replay doesn't have to start from the beginning of time.

## Invariant Checking

`OrderBook::debug_assert_invariants()` runs after every call to `matching::apply` in debug builds. It checks:

- Bids are sorted descending, asks are sorted ascending.
- The book is not crossed (best bid < best ask).
- No empty price levels exist (they should be cleaned up after the last order is removed).
- `total_qty` cache on each level matches the sum of `remaining_qty` across its orders.
- Every order in the levels exists in the `order_index`, and vice versa.

These are `debug_assert!` zero cost in release builds. They caught several bugs during development.

## AI Usage

AI was used throughout development as a coding partner. Specifically:

- **Architecture discussion.** Talked through the design before writing code, data structure tradeoffs, the event sourcing approach, where determinism could break.
- **Implementation.** Used AI to generate the initial module structure and matching logic, then iterated on it, fixing borrow checker issues, tightening the API surface, removing dead code.
- **Edge case discovery.** Surfaced edge cases like double-cancel, cancel-after-fill, replace that sweeps multiple levels, qty=1 boundary, and FIFO integrity after mid-queue cancels.
- **Test generation.** AI wrote the bulk of the test suite. I reviewed and adjusted assertions.
- **Refactoring.** Extracted shared test helpers, split Engine into its own module, removed unused code, all done with AI assistance.

All code was reviewed and understood before committing. The architectural decisions are mine; the AI helped me execute faster and catch things I might have missed.
