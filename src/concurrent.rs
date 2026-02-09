//! MPSC concurrent intake layer.
//!
//! Multiple threads submit [`Command`]s through a clonable [`EngineHandle`].
//! A dedicated engine thread receives them over an `mpsc` channel, feeds them
//! to [`Engine::submit`] one at a time, and sends each response back through
//! a per-request `sync_channel(1)`.
//!
//! The matching engine stays single-threaded — the channel serializes
//! concurrent submissions into sequential processing.

use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};

use crate::commands::Command;
use crate::engine::Engine;
use crate::execution_report::ExecutionReport;

/// Payload sent through the MPSC channel: a command paired with a
/// one-shot channel for the response.
struct EngineRequest {
    command: Command,
    respond: SyncSender<Vec<ExecutionReport>>,
}

/// Error returned when the engine thread has shut down (all handles
/// dropped or the thread panicked).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineShutdownError;

impl std::fmt::Display for EngineShutdownError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "engine thread has shut down")
    }
}

impl std::error::Error for EngineShutdownError {}

/// Clonable handle that callers use from any thread to submit
/// commands to the engine.
#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<EngineRequest>,
}

impl EngineHandle {
    /// Submit a command and block until the engine responds.
    ///
    /// Returns the execution reports produced by the engine, or
    /// [`EngineShutdownError`] if the engine thread is no longer running.
    pub fn submit(&self, command: Command) -> Result<Vec<ExecutionReport>, EngineShutdownError> {
        let (respond_tx, respond_rx) = mpsc::sync_channel(1);
        let request = EngineRequest {
            command,
            respond: respond_tx,
        };
        self.tx.send(request).map_err(|_| EngineShutdownError)?;
        respond_rx.recv().map_err(|_| EngineShutdownError)
    }
}

/// Spawn the engine on a dedicated thread and return a clonable handle.
///
/// The engine thread exits when all [`EngineHandle`] clones are dropped.
pub fn spawn_engine() -> EngineHandle {
    let (handle, _join) = spawn_engine_recoverable();
    handle
}

/// Same as [`spawn_engine`], but also returns the [`JoinHandle`] so the
/// caller can retrieve the final [`Engine`] state after shutdown.
///
/// Drop all [`EngineHandle`] clones, then call `join_handle.join()` to
/// get the engine back (with its journal and book).
pub fn spawn_engine_recoverable() -> (EngineHandle, JoinHandle<Engine>) {
    let (tx, rx) = mpsc::channel::<EngineRequest>();

    let join = thread::spawn(move || {
        let mut engine = Engine::new();
        while let Ok(req) = rx.recv() {
            let reports = engine.submit(req.command);
            // If the caller dropped their receiver, that's fine — we
            // still processed the command. Ignore send errors.
            let _ = req.respond.send(reports);
        }
        engine
    });

    (EngineHandle { tx }, join)
}
