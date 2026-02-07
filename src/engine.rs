use crate::book::OrderBook;
use crate::commands::{Command, SequencedEvent};
use crate::execution_report::ExecutionReport;
use crate::journal::{self, Journal};
use crate::matching;

/// Top-level entry point. Sequences commands, journals them,
/// and feeds them to the matching engine.
pub struct Engine {
    pub book: OrderBook,
    pub journal: Journal,
}

impl Engine {
    pub fn new() -> Self {
        Self {
            book: OrderBook::new(),
            journal: Journal::new(),
        }
    }

    pub fn submit(&mut self, command: Command) -> Vec<ExecutionReport> {
        let seq = self.book.next_seq();
        let event = SequencedEvent { seq, command };
        self.journal.append(event);

        let event_ref = self.journal.last().unwrap();
        matching::apply(&mut self.book, event_ref)
    }

    pub fn replay_from_journal(journal: &Journal) -> Self {
        let (book, _) = journal::replay(journal);
        Self {
            book,
            journal: journal.clone(),
        }
    }

    /// Replay the journal from scratch and compare — returns true if
    /// the replayed book matches the live book.
    pub fn verify_determinism(&self) -> bool {
        let (replayed, _) = journal::replay(&self.journal);
        replayed.bids == self.book.bids
            && replayed.asks == self.book.asks
            && replayed.order_index == self.book.order_index
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}
