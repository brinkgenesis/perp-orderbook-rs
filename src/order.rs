use crate::types::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub id: OrderId,
    pub client_order_id: OrderId,
    pub side: Side,
    pub order_type: OrderType,
    pub price: Price,
    pub original_qty: Qty,
    pub remaining_qty: Qty,
    /// Determines FIFO priority within a price level.
    pub seq: SeqNum,
}

impl Order {
    pub fn new(
        id: OrderId,
        client_order_id: OrderId,
        side: Side,
        order_type: OrderType,
        price: Price,
        qty: Qty,
        seq: SeqNum,
    ) -> Self {
        Self {
            id,
            client_order_id,
            side,
            order_type,
            price,
            original_qty: qty,
            remaining_qty: qty,
            seq,
        }
    }

    pub fn filled_qty(&self) -> Qty {
        self.original_qty - self.remaining_qty
    }
}
