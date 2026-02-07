mod common;

use common::*;
use perp_ob::*;

#[test]
fn test_replay_produces_identical_state() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 10000, 10);
    limit_buy(&mut engine, 2, 9900, 20);
    limit_sell(&mut engine, 3, 10100, 15);
    limit_sell(&mut engine, 4, 10200, 5);

    market_buy(&mut engine, 10, 8);
    engine.submit(Command::CancelOrder { order_id: 2 });
    engine.submit(Command::ReplaceOrder {
        order_id: 1,
        new_price: 10050,
        new_qty: 15,
    });
    market_sell(&mut engine, 20, 5);

    assert!(engine.verify_determinism());
}

#[test]
fn test_replay_produces_identical_reports() {
    let mut engine = Engine::new();
    let mut live_reports: Vec<Vec<ExecutionReport>> = Vec::new();

    let cmds = vec![
        Command::PlaceOrder {
            client_order_id: 1,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(10000),
            qty: 10,
        },
        Command::PlaceOrder {
            client_order_id: 2,
            side: Side::Sell,
            order_type: OrderType::Limit,
            price: Some(10100),
            qty: 5,
        },
        Command::PlaceOrder {
            client_order_id: 3,
            side: Side::Buy,
            order_type: OrderType::Market,
            price: None,
            qty: 3,
        },
        Command::CancelOrder { order_id: 1 },
        Command::PlaceOrder {
            client_order_id: 4,
            side: Side::Sell,
            order_type: OrderType::Limit,
            price: Some(9900),
            qty: 10,
        },
    ];

    for cmd in cmds {
        let reports = engine.submit(cmd);
        live_reports.push(reports);
    }

    let (_replayed_book, replay_reports) = perp_ob::journal::replay(&engine.journal);

    assert_eq!(live_reports.len(), replay_reports.len());
    for (live, replayed) in live_reports.iter().zip(replay_reports.iter()) {
        assert_eq!(live, replayed, "Reports diverged during replay");
    }
}

#[test]
fn test_empty_journal_replay() {
    let journal = Journal::new();
    let (book, reports) = perp_ob::journal::replay(&journal);

    assert_eq!(book.total_order_count(), 0);
    assert!(book.best_bid().is_none());
    assert!(book.best_ask().is_none());
    assert!(reports.is_empty());
}

#[test]
fn test_replay_with_rejections() {
    let mut engine = Engine::new();

    limit_buy(&mut engine, 1, 10000, 10);

    // Invalid: zero qty
    engine.submit(Command::PlaceOrder {
        client_order_id: 2,
        side: Side::Buy,
        order_type: OrderType::Limit,
        price: Some(10000),
        qty: 0,
    });

    // Invalid: cancel non-existent
    engine.submit(Command::CancelOrder { order_id: 999 });

    limit_sell(&mut engine, 3, 10100, 5);

    assert!(engine.verify_determinism());
}

#[test]
fn test_replay_complex_scenario() {
    let mut engine = Engine::new();

    for i in 0..20 {
        limit_buy(&mut engine, i + 1, 10000 - i * 10, (i + 1) * 5);
    }

    for i in 0..20 {
        limit_sell(&mut engine, 100 + i + 1, 10100 + i * 10, (i + 1) * 3);
    }

    market_buy(&mut engine, 1000, 50);
    market_sell(&mut engine, 1001, 100);

    for id in [3, 7, 15, 25, 30] {
        engine.submit(Command::CancelOrder { order_id: id });
    }

    engine.submit(Command::ReplaceOrder {
        order_id: 5,
        new_price: 10050,
        new_qty: 50,
    });

    assert!(engine.verify_determinism());
    assert_eq!(engine.journal.len(), 48);
}

#[test]
fn test_journal_since() {
    let mut journal = Journal::new();

    journal.append(SequencedEvent {
        seq: 1,
        command: Command::PlaceOrder {
            client_order_id: 1,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(10000),
            qty: 10,
        },
    });
    journal.append(SequencedEvent {
        seq: 2,
        command: Command::PlaceOrder {
            client_order_id: 2,
            side: Side::Sell,
            order_type: OrderType::Limit,
            price: Some(10100),
            qty: 5,
        },
    });
    journal.append(SequencedEvent {
        seq: 3,
        command: Command::CancelOrder { order_id: 1 },
    });

    let events = journal.since(1);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].seq, 2);
    assert_eq!(events[1].seq, 3);

    let events = journal.since(0);
    assert_eq!(events.len(), 3);

    let events = journal.since(3);
    assert_eq!(events.len(), 0);
}

// ═══════════════════════════════════════════════════════════════════════════
// STRESS + REPLAY
// ═══════════════════════════════════════════════════════════════════════════

#[test]
fn test_many_orders_and_replay() {
    let mut engine = Engine::new();

    for i in 0..1000_u64 {
        engine.submit(Command::PlaceOrder {
            client_order_id: i + 1,
            side: Side::Buy,
            order_type: OrderType::Limit,
            price: Some(10000 - (i % 100)),
            qty: 10,
        });
    }
    for i in 0..1000_u64 {
        engine.submit(Command::PlaceOrder {
            client_order_id: 10000 + i + 1,
            side: Side::Sell,
            order_type: OrderType::Limit,
            price: Some(10100 + (i % 100)),
            qty: 10,
        });
    }

    assert_eq!(engine.book.total_order_count(), 2000);
    assert_book_not_crossed(&engine.book);

    market_buy(&mut engine, 50000, 500);
    market_sell(&mut engine, 50001, 500);

    assert_book_not_crossed(&engine.book);
    assert!(engine.verify_determinism());
}
