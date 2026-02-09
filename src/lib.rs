//! Minimal off-chain perpetual order book.
//!
//! Fixed-point `u64` arithmetic, FIFO price-time priority matching,
//! and deterministic replay via an append-only event journal.

pub mod book;
pub mod commands;
pub mod concurrent;
pub mod engine;
pub mod execution_report;
pub mod journal;
pub mod matching;
pub mod order;
pub mod types;

pub use book::OrderBook;
pub use commands::{Command, SequencedEvent};
pub use concurrent::{spawn_engine, spawn_engine_recoverable, EngineHandle, EngineShutdownError};
pub use engine::Engine;
pub use execution_report::{ExecutionReport, RejectReason};
pub use journal::Journal;
pub use order::Order;
pub use types::*;
