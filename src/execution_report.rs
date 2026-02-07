use crate::types::*;

/// Outbound reports produced by `apply()`. Every state mutation emits one or more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionReport {
    Accepted {
        order_id: OrderId,
        client_order_id: OrderId,
        seq: SeqNum,
    },
    Rejected {
        client_order_id: OrderId,
        reason: RejectReason,
    },
    Fill {
        maker_order_id: OrderId,
        taker_order_id: OrderId,
        price: Price,
        qty: Qty,
        seq: SeqNum,
    },
    Cancelled {
        order_id: OrderId,
        remaining_qty: Qty,
        seq: SeqNum,
    },
    Replaced {
        old_order_id: OrderId,
        new_order_id: OrderId,
        new_price: Price,
        new_qty: Qty,
        seq: SeqNum,
    },
    /// Market order residual cancelled (IOC semantics).
    MarketOrderCancelledResidue {
        order_id: OrderId,
        filled_qty: Qty,
        cancelled_qty: Qty,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    NoLiquidity,
    UnknownOrderId,
    InvalidPrice,
    InvalidQuantity,
    MarketOrderWithPrice,
    LimitOrderWithoutPrice,
}

impl std::fmt::Display for ExecutionReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecutionReport::Accepted {
                order_id,
                client_order_id,
                seq,
            } => write!(
                f,
                "ACCEPTED order_id={} client_id={} seq={}",
                order_id, client_order_id, seq
            ),
            ExecutionReport::Rejected {
                client_order_id,
                reason,
            } => write!(
                f,
                "REJECTED client_id={} reason={:?}",
                client_order_id, reason
            ),
            ExecutionReport::Fill {
                maker_order_id,
                taker_order_id,
                price,
                qty,
                seq,
            } => write!(
                f,
                "FILL maker={} taker={} price={} qty={} seq={}",
                maker_order_id, taker_order_id, price, qty, seq
            ),
            ExecutionReport::Cancelled {
                order_id,
                remaining_qty,
                seq,
            } => write!(
                f,
                "CANCELLED order_id={} remaining_qty={} seq={}",
                order_id, remaining_qty, seq
            ),
            ExecutionReport::Replaced {
                old_order_id,
                new_order_id,
                new_price,
                new_qty,
                seq,
            } => write!(
                f,
                "REPLACED old={} new={} price={} qty={} seq={}",
                old_order_id, new_order_id, new_price, new_qty, seq
            ),
            ExecutionReport::MarketOrderCancelledResidue {
                order_id,
                filled_qty,
                cancelled_qty,
            } => write!(
                f,
                "MKT_CANCEL order_id={} filled={} cancelled={}",
                order_id, filled_qty, cancelled_qty
            ),
        }
    }
}
