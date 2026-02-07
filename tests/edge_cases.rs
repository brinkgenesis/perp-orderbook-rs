mod common;

use common::*;
use perp_ob::*;

// ═══════════════════════════════════════════════════════════════════════════
// BOOK INVARIANT CHECKS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_book_never_crosses_after_limit_orders() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 10);
    limit_buy(&mut engine, 2, 10000, 10);

    assert_eq!(engine.book.total_order_count(), 0);
    assert_book_not_crossed(&engine.book);
}

#[test]
fn test_book_never_crosses_aggressive_limit() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);
    limit_buy(&mut engine, 2, 10500, 10);

    assert_book_not_crossed(&engine.book);

    limit_sell(&mut engine, 3, 10600, 10);

    assert_book_not_crossed(&engine.book);
}

// ═══════════════════════════════════════════════════════════════════════════
// FILL CONSERVATION
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_fill_qty_conservation() {
    let mut engine = Engine::new();
    let mut total_buy_fills: Qty = 0;
    let mut total_sell_fills: Qty = 0;

    limit_sell(&mut engine, 1, 10000, 10);
    limit_sell(&mut engine, 2, 10100, 20);

    let reports = market_buy(&mut engine, 10, 15);

    for r in &reports {
        if let ExecutionReport::Fill { qty, .. } = r {
            total_buy_fills += qty;
            total_sell_fills += qty;
        }
    }

    assert_eq!(total_buy_fills, total_sell_fills);
    assert_eq!(total_buy_fills, 15);
}

// ═══════════════════════════════════════════════════════════════════════════
// PARTIAL FILL EDGE CASES
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_partial_fill_leaves_correct_residual() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 10);
    market_buy(&mut engine, 2, 3);

    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.asks[0].total_qty, 7);
    assert_eq!(engine.book.asks[0].orders[0].remaining_qty, 7);
}

#[test]
fn test_partial_fill_then_cancel_remaining() {
    let mut engine = Engine::new();

    let reports = limit_sell(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    market_buy(&mut engine, 2, 3);

    let reports = engine.submit(Command::CancelOrder { order_id });

    let cancelled = reports.iter().find_map(|r| match r {
        ExecutionReport::Cancelled {
            remaining_qty, ..
        } => Some(*remaining_qty),
        _ => None,
    });
    assert_eq!(cancelled, Some(7));
    assert_eq!(engine.book.total_order_count(), 0);
}

// ═══════════════════════════════════════════════════════════════════════════
// CANCEL EDGE CASES
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_cancel_filled_order() {
    let mut engine = Engine::new();

    let reports = limit_sell(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    market_buy(&mut engine, 2, 10);
    assert_eq!(engine.book.total_order_count(), 0);

    let reports = engine.submit(Command::CancelOrder { order_id });
    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::UnknownOrderId));
}

#[test]
fn test_double_cancel() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::CancelOrder { order_id });
    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Cancelled { .. })));

    let reports = engine.submit(Command::CancelOrder { order_id });
    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::UnknownOrderId));
}

// ═══════════════════════════════════════════════════════════════════════════
// REPLACE EDGE CASES
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_replace_with_zero_price_rejected() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::ReplaceOrder {
        order_id,
        new_price: 0,
        new_qty: 10,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Rejected { .. })));
    assert!(engine.book.has_order(order_id));
}

#[test]
fn test_replace_with_zero_qty_rejected() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 1, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::ReplaceOrder {
        order_id,
        new_price: 10000,
        new_qty: 0,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Rejected { .. })));
    assert!(engine.book.has_order(order_id));
}

#[test]
fn test_replace_that_immediately_matches() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);

    let reports = limit_buy(&mut engine, 2, 9900, 10);
    let bid_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::ReplaceOrder {
        order_id: bid_id,
        new_price: 10000,
        new_qty: 10,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. })));
    assert_eq!(total_fill_qty(&reports), 5);
    assert!(has_accepted(&reports));
}

#[test]
fn test_replace_fully_fills() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 10);

    let reports = limit_buy(&mut engine, 2, 9900, 10);
    let bid_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::ReplaceOrder {
        order_id: bid_id,
        new_price: 10000,
        new_qty: 10,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. })));
    assert_eq!(total_fill_qty(&reports), 10);
    assert!(!has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 0);
}

#[test]
fn test_replace_partially_filled_order() {
    let mut engine = Engine::new();

    let reports = limit_sell(&mut engine, 1, 10000, 10);
    let sell_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    let reports = market_buy(&mut engine, 2, 3);
    assert_eq!(total_fill_qty(&reports), 3);

    let reports = engine.submit(Command::ReplaceOrder {
        order_id: sell_id,
        new_price: 10200,
        new_qty: 15,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. })));
    assert!(has_accepted(&reports));

    assert!(!engine.book.has_order(sell_id));
    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_ask(), Some(10200));
    assert_eq!(engine.book.asks[0].total_qty, 15);
    assert_eq!(engine.book.asks[0].orders[0].remaining_qty, 15);

    let new_accepted = reports.iter().find_map(|r| match r {
        ExecutionReport::Accepted {
            client_order_id, ..
        } => Some(*client_order_id),
        _ => None,
    });
    assert_eq!(new_accepted, Some(1));
}

#[test]
fn test_replace_preserves_client_order_id() {
    let mut engine = Engine::new();

    let reports = limit_buy(&mut engine, 42, 10000, 10);
    let order_id = match &reports[0] {
        ExecutionReport::Accepted {
            order_id,
            client_order_id,
            ..
        } => {
            assert_eq!(*client_order_id, 42);
            *order_id
        }
        _ => panic!("expected Accepted"),
    };

    let reports = engine.submit(Command::ReplaceOrder {
        order_id,
        new_price: 10100,
        new_qty: 20,
    });

    let new_client_id = reports.iter().find_map(|r| match r {
        ExecutionReport::Accepted {
            client_order_id, ..
        } => Some(*client_order_id),
        _ => None,
    });
    assert_eq!(new_client_id, Some(42));
}

// ═══════════════════════════════════════════════════════════════════════════
// GLOBAL INVARIANTS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_sequence_monotonicity_across_session() {
    let mut engine = Engine::new();
    let mut all_seqs: Vec<SeqNum> = Vec::new();

    let commands: Vec<Command> = vec![
        Command::PlaceOrder { client_order_id: 1, side: Side::Buy, order_type: OrderType::Limit, price: Some(10000), qty: 10 },
        Command::PlaceOrder { client_order_id: 2, side: Side::Buy, order_type: OrderType::Limit, price: Some(9900), qty: 20 },
        Command::PlaceOrder { client_order_id: 3, side: Side::Sell, order_type: OrderType::Limit, price: Some(10100), qty: 15 },
        Command::PlaceOrder { client_order_id: 4, side: Side::Sell, order_type: OrderType::Limit, price: Some(10200), qty: 5 },
        Command::PlaceOrder { client_order_id: 10, side: Side::Buy, order_type: OrderType::Market, price: None, qty: 12 },
        Command::CancelOrder { order_id: 2 },
        Command::ReplaceOrder { order_id: 1, new_price: 10050, new_qty: 15 },
        Command::PlaceOrder { client_order_id: 20, side: Side::Sell, order_type: OrderType::Market, price: None, qty: 5 },
        Command::PlaceOrder { client_order_id: 30, side: Side::Buy, order_type: OrderType::Limit, price: Some(9800), qty: 50 },
        Command::PlaceOrder { client_order_id: 31, side: Side::Sell, order_type: OrderType::Limit, price: Some(10500), qty: 50 },
    ];

    for cmd in commands {
        let reports = engine.submit(cmd);
        for report in &reports {
            let seq = match report {
                ExecutionReport::Accepted { seq, .. } => Some(*seq),
                ExecutionReport::Fill { seq, .. } => Some(*seq),
                ExecutionReport::Cancelled { seq, .. } => Some(*seq),
                ExecutionReport::Replaced { seq, .. } => Some(*seq),
                ExecutionReport::Rejected { .. } => None,
                ExecutionReport::MarketOrderCancelledResidue { .. } => None,
            };
            if let Some(s) = seq {
                all_seqs.push(s);
            }
        }
    }

    for window in all_seqs.windows(2) {
        assert!(
            window[0] < window[1],
            "Sequence monotonicity violated: {} >= {}",
            window[0], window[1]
        );
    }

    assert!(
        all_seqs.len() >= 10,
        "Expected at least 10 sequenced reports, got {}",
        all_seqs.len()
    );
}

// ═══════════════════════════════════════════════════════════════════════════
// FIFO INTEGRITY UNDER CANCEL
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_cancel_middle_of_fifo_preserves_order() {
    let mut engine = Engine::new();

    // Place 5 asks at the same price: A, B, C, D, E
    let ids: Vec<OrderId> = (1..=5)
        .map(|i| {
            let reports = limit_sell(&mut engine, i, 10000, 10);
            match &reports[0] {
                ExecutionReport::Accepted { order_id, .. } => *order_id,
                _ => panic!("expected Accepted"),
            }
        })
        .collect();

    // Cancel C (middle)
    let reports = engine.submit(Command::CancelOrder { order_id: ids[2] });
    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Cancelled { .. })));

    // Queue is now [A, B, D, E]. Drain one at a time and verify FIFO order.
    let expected = [ids[0], ids[1], ids[3], ids[4]];
    for (i, &expected_id) in expected.iter().enumerate() {
        let reports = market_buy(&mut engine, 100 + i as OrderId, 10);
        let maker = reports
            .iter()
            .find_map(|r| match r {
                ExecutionReport::Fill {
                    maker_order_id, ..
                } => Some(*maker_order_id),
                _ => None,
            })
            .unwrap();
        assert_eq!(maker, expected_id);
    }

    assert_eq!(engine.book.total_order_count(), 0);
}

// ═══════════════════════════════════════════════════════════════════════════
// LIQUIDITY DEPLETION CHAIN
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_sequential_market_orders_deplete_liquidity() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);
    limit_sell(&mut engine, 2, 10100, 5);
    limit_sell(&mut engine, 3, 10200, 5);

    // Buy 5 — fills 10000
    let reports = market_buy(&mut engine, 10, 5);
    assert_eq!(total_fill_qty(&reports), 5);
    assert_eq!(engine.book.total_order_count(), 2);

    // Buy 8 — fills 5@10100 + 3@10200
    let reports = market_buy(&mut engine, 11, 8);
    assert_eq!(total_fill_qty(&reports), 8);
    assert_eq!(engine.book.total_order_count(), 1);

    // Buy 10 — only 2 left at 10200, IOC cancel for remaining 8
    let reports = market_buy(&mut engine, 12, 10);
    assert_eq!(total_fill_qty(&reports), 2);
    assert!(reports.iter().any(|r| matches!(
        r,
        ExecutionReport::MarketOrderCancelledResidue {
            filled_qty: 2,
            cancelled_qty: 8,
            ..
        }
    )));
    assert_eq!(engine.book.total_order_count(), 0);

    // Buy again — no liquidity
    let reports = market_buy(&mut engine, 13, 5);
    assert!(has_rejected(&reports));
    let reason = reports.iter().find_map(|r| match r {
        ExecutionReport::Rejected { reason, .. } => Some(*reason),
        _ => None,
    });
    assert_eq!(reason, Some(RejectReason::NoLiquidity));
}

// ═══════════════════════════════════════════════════════════════════════════
// MINIMUM UNIT BOUNDARY
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_qty_one_fill() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 1);

    let reports = market_buy(&mut engine, 2, 1);

    assert_eq!(total_fill_qty(&reports), 1);
    let fill = reports.iter().find_map(|r| match r {
        ExecutionReport::Fill { qty, price, .. } => Some((*qty, *price)),
        _ => None,
    });
    assert_eq!(fill, Some((1, 10000)));
    assert_eq!(engine.book.total_order_count(), 0);
}

#[test]
fn test_qty_one_partial_fill() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 3);

    let reports = market_buy(&mut engine, 2, 1);
    assert_eq!(total_fill_qty(&reports), 1);
    assert_eq!(engine.book.asks[0].orders[0].remaining_qty, 2);

    let reports = market_buy(&mut engine, 3, 1);
    assert_eq!(total_fill_qty(&reports), 1);
    assert_eq!(engine.book.asks[0].orders[0].remaining_qty, 1);

    let reports = market_buy(&mut engine, 4, 1);
    assert_eq!(total_fill_qty(&reports), 1);
    assert_eq!(engine.book.total_order_count(), 0);
}

// ═══════════════════════════════════════════════════════════════════════════
// REPLACE SWEEPS MULTIPLE LEVELS
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_replace_sweeps_multiple_contra_levels() {
    let mut engine = Engine::new();

    limit_sell(&mut engine, 1, 10000, 5);
    limit_sell(&mut engine, 2, 10100, 5);
    limit_sell(&mut engine, 3, 10200, 5);

    let reports = limit_buy(&mut engine, 10, 9800, 20);
    let bid_id = match &reports[0] {
        ExecutionReport::Accepted { order_id, .. } => *order_id,
        _ => panic!("expected Accepted"),
    };

    // Replace to 10200 with qty=12 — sweeps 5+5+2
    let reports = engine.submit(Command::ReplaceOrder {
        order_id: bid_id,
        new_price: 10200,
        new_qty: 12,
    });

    assert!(reports
        .iter()
        .any(|r| matches!(r, ExecutionReport::Replaced { .. })));
    assert_eq!(total_fill_qty(&reports), 12);

    let fill_prices: Vec<Price> = reports
        .iter()
        .filter_map(|r| match r {
            ExecutionReport::Fill { price, .. } => Some(*price),
            _ => None,
        })
        .collect();
    assert_eq!(fill_prices, vec![10000, 10100, 10200]);

    assert!(!has_accepted(&reports));
    assert_eq!(engine.book.total_order_count(), 1);
    assert_eq!(engine.book.best_ask(), Some(10200));
    assert_eq!(engine.book.asks[0].total_qty, 3);
}
