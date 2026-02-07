use crate::types::*;

/// Inbound commands — user intent before sequencing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    PlaceOrder {
        client_order_id: OrderId,
        side: Side,
        order_type: OrderType,
        price: Option<Price>,
        qty: Qty,
    },
    CancelOrder {
        order_id: OrderId,
    },
    /// Cancel + re-insert. Always loses FIFO priority.
    ReplaceOrder {
        order_id: OrderId,
        new_price: Price,
        new_qty: Qty,
    },
}

/// A command assigned a sequence number. The unit of journaling —
/// the matching engine only processes these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequencedEvent {
    pub seq: SeqNum,
    pub command: Command,
}
