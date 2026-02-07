mod common;

use common::*;
use perp_ob::*;

// ═══════════════════════════════════════════════════════════════════════════
// BASIC LIMIT ORDER TESTS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_limit_order_rests_on_book() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);

    assert!(has_accepted(&reports));
    assert_eq!(count_fills(&reports), 0);
    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_bid(), Some(10000));
}

#[test]
fn test_limit_order_both_sides() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 10000, 10);
    limit_sell(&mut engine, 2, 10100, 5);

    assert_eq!(engine.book.total_order_count(), 2);
    assert_eq!(engine.book.best_bid(), Some(10000));
    assert_eq!(engine.book.best_ask(), Some(10100));
    assert_eq!(engine.book.spread(), Some(100));
}

#[test]
fn test_limit_order_crosses_spread_full_fill() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 10);
    let reports = limit_buy(&mut engine, 2, 10000, 10);

    assert_eq!(count_fills(&reports), 1);
    assert_eq!(total_fill_qty(&reports), 10);
    assert!(!has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 0);
}

#[test]
fn test_limit_order_crosses_partial_fill() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);
    let reports = limit_buy(&mut engine, 2, 10000, 10);

    assert_eq!(count_fills(&reports), 1);
    assert_eq!(total_fill_qty(&reports), 5);
    assert!(has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_bid(), Some(10000));
    assert!(engine.book.best_ask().is_none());
}

#[test]
fn test_bid_sorted_descending() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 9800, 10);
    limit_buy(&mut engine, 2, 10000, 10);
    limit_buy(&mut engine, 3, 9900, 10);

    assert_eq!(engine.book.best_bid(), Some(10000));

    let bids = engine.book.top_bids(3);
    assert_eq!(bids[0].0, 10000);
    assert_eq!(bids[1].0, 9900);
    assert_eq!(bids[2].0, 9800);
}

#[test]
fn test_ask_sorted_ascending() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10200, 10);
    limit_sell(&mut engine, 2, 10000, 10);
    limit_sell(&mut engine, 3, 10100, 10);

    assert_eq!(engine.book.best_ask(), Some(10000));

    let asks = engine.book.top_asks(3);
    assert_eq!(asks[0].0, 10000);
    assert_eq!(asks[1].0, 10100);
    assert_eq!(asks[2].0, 10200);
}

// ═══════════════════════════════════════════════════════════════════════════
// FIFO MATCHING
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_fifo_same_price_level() {
    let mut engine = Engine::new();

    let r1 = limit_sell(&mut engine, 1, 10000, 5);
    let r2 = limit_sell(&mut engine, 2, 10000, 5);

    let first_order_id = match &r1[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };
    let second_order_id = match &r2[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    // Buy 3 — should fill against first resting order (FIFO)
    let reports = market_buy(&mut engine, 100, 3);
    let fill = reports
        .iter()
        .find_map(|r| match r {
            ExecutionReport::Fill {
                maker_order_id, ..
            } => Some(*maker_order_id),
            _ => None,
        })
        .unwrap();

    assert_eq!(fill, first_order_id);

    // Buy 5 more — remaining 2 from first, then 3 from second
    let reports = market_buy(&mut engine, 101, 5);
    let fills: Vec<_> = reports
        .iter()
        .filter_map(|r| match r {
            ExecutionReport::Fill {
                maker_order_id,
                qty,
                ..
            } => Some((*maker_order_id, *qty)),
            _ => None,
        })
        .collect();

    assert_eq!(fills.len(), 2);
    assert_eq!(fills[0], (first_order_id, 2));
    assert_eq!(fills[1], (second_order_id, 3));
}

// ═══════════════════════════════════════════════════════════════════════════
// MARKET ORDERS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_market_buy_full_fill() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 10);

    let reports = market_buy(&mut engine, 100, 10);

    assert_eq!(count_fills(&reports), 1);
    assert_eq!(total_fill_qty(&reports), 10);
    assert_eq!(engine.book.total_order_count(), 0);
}

#[test]
fn test_market_buy_sweeps_multiple_levels() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);
    limit_sell(&mut engine, 2, 10100, 5);
    limit_sell(&mut engine, 3, 10200, 5);

    let reports = market_buy(&mut engine, 100, 12);

    assert_eq!(count_fills(&reports), 3);
    assert_eq!(total_fill_qty(&reports), 12);
    assert_eq!(engine.book.total_order_count(), 1);
}

#[test]
fn test_market_order_no_liquidity() {
    let mut engine = Engine::new();

    let reports = market_buy(&mut engine, 100, 10);

    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::NoLiquidity));
}

#[test]
fn test_market_sell_no_liquidity() {
    let mut engine = Engine::new();

    let reports = market_sell(&mut engine, 100, 10);

    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::NoLiquidity));
}

#[test]
fn test_market_order_partial_fill_ioc() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);

    let reports = market_buy(&mut engine, 100, 20);

    assert_eq!(total_fill_qty(&reports), 5);
    assert!(reports.iter().any(|r| {
        matches!(
            r,
            ExecutionReport::MarketOrderCancelledResidue {
                filled_qty: 5,
                cancelled_qty: 15,
                ..
            }
        )
    }));
}

#[test]
fn test_market_sell() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 10000, 10);

    let reports = market_sell(&mut engine, 100, 10);

    assert_eq!(count_fills(&reports), 1);
    assert_eq!(total_fill_qty(&reports), 10);
    assert_eq!(engine.book.total_order_count(), 0);
}

// ═══════════════════════════════════════════════════════════════════════════
// CANCEL
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_cancel_resting_order() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    assert_eq!(engine.book.total_order_count(), 1);

    let reports = engine.submit(Command::CancelOrder { order_id });

    assert!(reports.iter().any(|r| matches!(
        r,
        ExecutionReport::Cancelled {
            remaining_qty: 10,
            ..
        }
    )));
    assert_eq!(engine.book.total_order_count(), 0);
}

#[test]
fn test_cancel_unknown_order() {
    let mut engine = Engine::new();

    let reports = engine.submit(Command::CancelOrder { order_id: 9999 });

    assert!(has_rejected(&reports));
}

#[test]
fn test_cancel_cleans_up_empty_level() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    engine.submit(Command::CancelOrder { order_id });

    assert_eq!(engine.book.bids.len(), 0);
}

// ═══════════════════════════════════════════════════════════════════════════
// REPLACE
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_replace_order() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::ReplaceOrder {
        order_id,
        new_price: 10100,
        new_qty: 20,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. })));
    assert!(has_accepted(&reports));
    assert!(!engine.book.has_order(order_id));
    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_bid(), Some(10100));
}

#[test]
fn test_replace_loses_fifo_priority() {
    let mut engine = Engine::new();

    let r1 = limit_buy(&mut engine, 1, 10000, 10);
    let first_id = match &r1[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };
    let r2 = limit_buy(&mut engine, 2, 10000, 10);
    let second_id = match &r2[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    // Replace first order at same price — loses FIFO priority
    let reports = engine.submit(Command::ReplaceOrder {
        order_id: first_id,
        new_price: 10000,
        new_qty: 10,
    });
    let new_id = match reports
        .iter()
        .find(|r| matches!(r, ExecutionReport::Replaced { .. }))
        .unwrap()
    {
        ExecutionReport::Replaced { new_order_id, .. } => *new_order_id,
        _ => unreachable!(),
    };

    // Sell — second_id fills first (it has FIFO priority now)
    let reports = market_sell(&mut engine, 100, 5);
    let maker = reports
        .iter()
        .find_map(|r| match r {
            ExecutionReport::Fill {
                maker_order_id, ..
            } => Some(*maker_order_id),
            _ => None,
        })
        .unwrap();

    assert_eq!(maker, second_id);
    assert_ne!(maker, new_id);
}

#[test]
fn test_replace_unknown_order() {
    let mut engine = Engine::new();

    let reports = engine.submit(Command::ReplaceOrder {
        order_id: 9999,
        new_price: 10000,
        new_qty: 10,
    });

    assert!(has_rejected(&reports));
}

// ═══════════════════════════════════════════════════════════════════════════
// VALIDATION / REJECTION
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_reject_zero_qty() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 0);

    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::InvalidQuantity));
}

#[test]
fn test_reject_limit_without_price() {
    let mut engine = Engine::new();

    let reports = engine.submit(Command::PlaceOrder {
        client_order_id: 1,
        side: Side::Buy,
        order_type: OrderType::Limit,
        price: None,
        qty: 10,
    });

    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::LimitOrderWithoutPrice));
}

#[test]
fn test_reject_market_with_price() {
    let mut engine = Engine::new();

    let reports = engine.submit(Command::PlaceOrder {
        client_order_id: 1,
        side: Side::Buy,
        order_type: OrderType::Market,
        price: Some(10000),
        qty: 10,
    });

    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::MarketOrderWithPrice));
}

#[test]
fn test_reject_zero_price_limit() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 0, 10);

    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::InvalidPrice));
}

// ═══════════════════════════════════════════════════════════════════════════
// PRICE GUARDS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_limit_buy_does_not_cross_higher_ask() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10100, 10);
    let reports = limit_buy(&mut engine, 2, 10000, 10);

    assert_eq!(count_fills(&reports), 0);
    assert!(has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 2);
}

#[test]
fn test_limit_sell_does_not_cross_lower_bid() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 9900, 10);
    let reports = limit_sell(&mut engine, 2, 10000, 10);

    assert_eq!(count_fills(&reports), 0);
    assert!(has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 2);
}

#[test]
fn test_fill_at_maker_price() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);

    // Aggressive limit buy at 10200 — fills at 10000 (maker's price)
    let reports = limit_buy(&mut engine, 2, 10200, 5);

    let fill_price = reports.iter().find_map(|r| match r {
        ExecutionReport::Fill { price, .. } => Some(*price),
        _ => None,
    });
    assert_eq!(fill_price, Some(10000));
}

// ═══════════════════════════════════════════════════════════════════════════
// COMPLEX SCENARIOS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_aggressive_limit_sweeps_through_levels() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 3);
    limit_sell(&mut engine, 2, 10100, 4);
    limit_sell(&mut engine, 3, 10200, 5);

    let reports = limit_buy(&mut engine, 10, 10200, 10);

    assert_eq!(total_fill_qty(&reports), 10);
    assert_eq!(count_fills(&reports), 3);
    assert!(!has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_ask(), Some(10200));
}

#[test]
fn test_aggressive_limit_sell_sweeps_bids() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 10000, 3);
    limit_buy(&mut engine, 2, 9900, 4);
    limit_buy(&mut engine, 3, 9800, 5);

    let reports = limit_sell(&mut engine, 10, 9800, 10);

    assert_eq!(total_fill_qty(&reports), 10);
    assert_eq!(count_fills(&reports), 3);
    assert!(!has_accepted(&reports));

    // Fills at maker (bid) prices, descending
    let fill_prices: Vec<Price> = reports
        .iter()
        .filter_map(|r| match r {
            ExecutionReport::Fill { price, .. } => Some(*price),
            _ => None,
        })
        .collect();
    assert_eq!(fill_prices, vec![10000, 9900, 9800]);

    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_bid(), Some(9800));
}

#[test]
fn test_multiple_orders_same_level_partial_drain() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);
    limit_sell(&mut engine, 2, 10000, 5);
    limit_sell(&mut engine, 3, 10000, 5);

    // Buy 7 — fills first fully (5) + second partially (2)
    let reports = market_buy(&mut engine, 100, 7);

    assert_eq!(total_fill_qty(&reports), 7);
    assert_eq!(count_fills(&reports), 2);
    assert_eq!(engine.book.total_order_count(), 2);
    assert_eq!(engine.book.asks[0].total_qty, 8);
}
