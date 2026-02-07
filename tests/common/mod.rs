#![allow(dead_code)]

use perp_ob::*;

pub fn limit_buy(engine: &mut Engine, client_id: OrderId, price: Price, qty: Qty) -> Vec<ExecutionReport> {
    engine.submit(Command::PlaceOrder {
        client_order_id: client_id,
        side: Side::Buy,
        order_type: OrderType::Limit,
        price: Some(price),
        qty,
    })
}

pub fn limit_sell(engine: &mut Engine, client_id: OrderId, price: Price, qty: Qty) -> Vec<ExecutionReport> {
    engine.submit(Command::PlaceOrder {
        client_order_id: client_id,
        side: Side::Sell,
        order_type: OrderType::Limit,
        price: Some(price),
        qty,
    })
}

pub fn market_buy(engine: &mut Engine, client_id: OrderId, qty: Qty) -> Vec<ExecutionReport> {
    engine.submit(Command::PlaceOrder {
        client_order_id: client_id,
        side: Side::Buy,
        order_type: OrderType::Market,
        price: None,
        qty,
    })
}

pub fn market_sell(engine: &mut Engine, client_id: OrderId, qty: Qty) -> Vec<ExecutionReport> {
    engine.submit(Command::PlaceOrder {
        client_order_id: client_id,
        side: Side::Sell,
        order_type: OrderType::Market,
        price: None,
        qty,
    })
}

pub fn count_fills(reports: &[ExecutionReport]) -> usize {
    reports
        .iter()
        .filter(|r| matches!(r, ExecutionReport::Fill { .. }))
        .count()
}

pub fn total_fill_qty(reports: &[ExecutionReport]) -> Qty {
    reports
        .iter()
        .filter_map(|r| match r {
            ExecutionReport::Fill { qty, .. } => Some(*qty),
            _ => None,
        })
        .sum()
}

pub fn has_accepted(reports: &[ExecutionReport]) -> bool {
    reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Accepted { .. }))
}

pub fn has_rejected(reports: &[ExecutionReport]) -> bool {
    reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Rejected { .. }))
}

pub fn assert_book_not_crossed(book: &OrderBook) {
    if let (Some(bid), Some(ask)) = (book.best_bid(), book.best_ask()) {
        assert!(bid < ask, "Book crossed: bid={} >= ask={}", bid, ask);
    }
}
