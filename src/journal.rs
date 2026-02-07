use crate::book::OrderBook;
use crate::commands::SequencedEvent;
use crate::execution_report::ExecutionReport;
use crate::matching;
use crate::types::*;

/// Append-only event log. Replaying from an empty `OrderBook` always
/// produces identical state — this is the determinism guarantee.
#[derive(Debug, Clone)]
pub struct Journal {
    events: Vec<SequencedEvent>,
}

impl Journal {
    pub fn new() -> Self {
        Self {
            events: Vec::new(),
        }
    }

    pub fn append(&mut self, event: SequencedEvent) {
        debug_assert!(
            self.events.last().is_none_or(|last| event.seq > last.seq),
            "Journal append out of order: {} <= {}",
            event.seq,
            self.events.last().map_or(0, |e| e.seq),
        );
        self.events.push(event);
    }

    pub fn events(&self) -> &[SequencedEvent] {
        &self.events
    }

    pub fn last(&self) -> Option<&SequencedEvent> {
        self.events.last()
    }

    /// Events with seq strictly greater than `seq`.
    pub fn since(&self, seq: SeqNum) -> &[SequencedEvent] {
        match self.events.binary_search_by_key(&seq, |e| e.seq) {
            Ok(idx) => &self.events[idx + 1..],
            Err(idx) => &self.events[idx..],
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

/// Replay entire journal into a fresh `OrderBook`, returning it alongside
/// every execution report produced.
pub fn replay(journal: &Journal) -> (OrderBook, Vec<Vec<ExecutionReport>>) {
    let mut book = OrderBook::new();
    let mut all_reports = Vec::with_capacity(journal.len());

    for event in journal.events() {
        let reports = matching::apply(&mut book, event);
        all_reports.push(reports);
    }

    (book, all_reports)
}
