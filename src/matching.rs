use crate::book::OrderBook;
use crate::commands::{Command, SequencedEvent};
use crate::execution_report::{ExecutionReport, RejectReason};
use crate::order::Order;
use crate::types::*;

/// Pure state machine: `apply(state, event) → (state', reports)`.
/// No I/O, no clock, no randomness. Deterministic under replay.
#[must_use]
pub fn apply(book: &mut OrderBook, event: &SequencedEvent) -> Vec<ExecutionReport> {
    // Sync seq counter: no-op during live (Engine already advanced it),
    // but necessary during replay where journal allocation didn't occur.
    book.next_seq = book.next_seq.max(event.seq + 1);

    let reports = match &event.command {
        Command::PlaceOrder {
            client_order_id,
            side,
            order_type,
            price,
            qty,
        } => handle_place_order(book, *client_order_id, *side, *order_type, *price, *qty),
        Command::CancelOrder { order_id } => handle_cancel(book, *order_id),
        Command::ReplaceOrder {
            order_id,
            new_price,
            new_qty,
        } => handle_replace(book, *order_id, *new_price, *new_qty),
    };

    book.debug_assert_invariants();
    reports
}

// ── Place Order ───────────────────────────────────────────────────────────

fn handle_place_order(
    book: &mut OrderBook,
    client_order_id: OrderId,
    side: Side,
    order_type: OrderType,
    price: Option<Price>,
    qty: Qty,
) -> Vec<ExecutionReport> {
    if qty == 0 {
        return vec![ExecutionReport::Rejected {
            client_order_id,
            reason: RejectReason::InvalidQuantity,
        }];
    }
    match order_type {
        OrderType::Limit => {
            if price.is_none() {
                return vec![ExecutionReport::Rejected {
                    client_order_id,
                    reason: RejectReason::LimitOrderWithoutPrice,
                }];
            }
            if price == Some(0) {
                return vec![ExecutionReport::Rejected {
                    client_order_id,
                    reason: RejectReason::InvalidPrice,
                }];
            }
        }
        OrderType::Market => {
            if price.is_some() {
                return vec![ExecutionReport::Rejected {
                    client_order_id,
                    reason: RejectReason::MarketOrderWithPrice,
                }];
            }
        }
    }

    let order_id = book.next_order_id();
    let seq = book.next_seq();

    // Sentinel prices: buy-market pays anything, sell-market accepts anything.
    let effective_price = match order_type {
        OrderType::Limit => price.unwrap(),
        OrderType::Market => match side {
            Side::Buy => Price::MAX,
            Side::Sell => 0,
        },
    };

    let mut order = Order::new(
        order_id, client_order_id, side, order_type, effective_price, qty, seq,
    );

    let mut reports = match_order(book, &mut order);

    if order.remaining_qty > 0 {
        match order_type {
            OrderType::Limit => {
                let accept_seq = book.next_seq();
                reports.push(ExecutionReport::Accepted {
                    order_id: order.id,
                    client_order_id,
                    seq: accept_seq,
                });
                book.insert_order(order);
            }
            OrderType::Market => {
                let filled = order.filled_qty();
                if filled == 0 {
                    reports.push(ExecutionReport::Rejected {
                        client_order_id,
                        reason: RejectReason::NoLiquidity,
                    });
                } else {
                    reports.push(ExecutionReport::MarketOrderCancelledResidue {
                        order_id: order.id,
                        filled_qty: filled,
                        cancelled_qty: order.remaining_qty,
                    });
                }
            }
        }
    }

    reports
}

/// FIFO matching: walk contra side from best price inward.
fn match_order(book: &mut OrderBook, incoming: &mut Order) -> Vec<ExecutionReport> {
    let mut reports = Vec::new();

    let contra = match incoming.side {
        Side::Buy => &mut book.asks,
        Side::Sell => &mut book.bids,
    };

    while incoming.remaining_qty > 0 {
        let Some(best_level) = contra.first_mut() else {
            break;
        };

        match incoming.side {
            Side::Buy if best_level.price > incoming.price => break,
            Side::Sell if best_level.price < incoming.price => break,
            _ => {}
        }

        while incoming.remaining_qty > 0 && !best_level.is_empty() {
            let resting = best_level.front_mut().unwrap();
            let fill_qty = incoming.remaining_qty.min(resting.remaining_qty);
            let maker_id = resting.id;
            let is_fully_filled = resting.remaining_qty == fill_qty;

            incoming.remaining_qty = incoming
                .remaining_qty
                .checked_sub(fill_qty)
                .expect("BUG: fill_qty > incoming.remaining_qty");

            resting.remaining_qty = resting
                .remaining_qty
                .checked_sub(fill_qty)
                .expect("BUG: fill_qty > resting.remaining_qty");

            // NLL: `resting` borrow ends here — safe to touch `best_level` fields.
            best_level.total_qty = best_level
                .total_qty
                .checked_sub(fill_qty)
                .expect("BUG: fill_qty > level total_qty");

            let fill_seq = book.next_seq;
            book.next_seq += 1;

            reports.push(ExecutionReport::Fill {
                maker_order_id: maker_id,
                taker_order_id: incoming.id,
                price: best_level.price,
                qty: fill_qty,
                seq: fill_seq,
            });

            if is_fully_filled {
                let removed = best_level.pop_front().unwrap();
                book.order_index.remove(&removed.id);
            }
        }

        if best_level.is_empty() {
            contra.remove(0);
        }
    }

    reports
}

// ── Cancel ────────────────────────────────────────────────────────────────

fn handle_cancel(book: &mut OrderBook, order_id: OrderId) -> Vec<ExecutionReport> {
    match book.remove_order(order_id) {
        Some(order) => {
            let seq = book.next_seq();
            vec![ExecutionReport::Cancelled {
                order_id,
                remaining_qty: order.remaining_qty,
                seq,
            }]
        }
        None => vec![ExecutionReport::Rejected {
            client_order_id: order_id,
            reason: RejectReason::UnknownOrderId,
        }],
    }
}

// ── Replace (cancel + new order, loses FIFO priority) ─────────────────────

fn handle_replace(
    book: &mut OrderBook,
    order_id: OrderId,
    new_price: Price,
    new_qty: Qty,
) -> Vec<ExecutionReport> {
    if new_price == 0 {
        return vec![ExecutionReport::Rejected {
            client_order_id: order_id,
            reason: RejectReason::InvalidPrice,
        }];
    }
    if new_qty == 0 {
        return vec![ExecutionReport::Rejected {
            client_order_id: order_id,
            reason: RejectReason::InvalidQuantity,
        }];
    }

    let old_order = match book.remove_order(order_id) {
        Some(o) => o,
        None => {
            return vec![ExecutionReport::Rejected {
                client_order_id: order_id,
                reason: RejectReason::UnknownOrderId,
            }];
        }
    };

    let new_order_id = book.next_order_id();
    let new_seq = book.next_seq();

    let mut new_order = Order::new(
        new_order_id,
        old_order.client_order_id,
        old_order.side,
        OrderType::Limit,
        new_price,
        new_qty,
        new_seq,
    );

    let mut reports = vec![ExecutionReport::Replaced {
        old_order_id: order_id,
        new_order_id,
        new_price,
        new_qty,
        seq: new_seq,
    }];

    let fill_reports = match_order(book, &mut new_order);
    reports.extend(fill_reports);

    if new_order.remaining_qty > 0 {
        let accept_seq = book.next_seq();
        reports.push(ExecutionReport::Accepted {
            order_id: new_order.id,
            client_order_id: old_order.client_order_id,
            seq: accept_seq,
        });
        book.insert_order(new_order);
    }

    reports
}
