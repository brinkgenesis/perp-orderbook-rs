use perp_ob::*;

fn main() {
    println!("═══════════════════════════════════════════════════");
    println!("  Perpetual Order Book — Demo");
    println!("═══════════════════════════════════════════════════\n");

    let mut engine = Engine::new();

    // Seed the book
    println!("▸ Seeding the book with limit orders\n");

    let seed_orders = [
        (Side::Buy, 10000_u64, 10_u64),
        (Side::Buy, 10000, 5),
        (Side::Buy, 9900, 20),
        (Side::Buy, 9800, 15),
        (Side::Sell, 10100, 8),
        (Side::Sell, 10100, 12),
        (Side::Sell, 10200, 25),
        (Side::Sell, 10300, 10),
    ];

    for (i, (side, price, qty)) in seed_orders.iter().enumerate() {
        let reports = engine.submit(Command::PlaceOrder {
            client_order_id: (i + 1) as OrderId,
            side: *side,
            order_type: OrderType::Limit,
            price: Some(*price),
            qty: *qty,
        });
        for r in &reports {
            println!("  {}", r);
        }
    }
    println!("\n{}", engine.book);

    // Market buy — partial fill across levels
    println!("▸ Market BUY for 15\n");
    let reports = engine.submit(Command::PlaceOrder {
        client_order_id: 100,
        side: Side::Buy,
        order_type: OrderType::Market,
        price: None,
        qty: 15,
    });
    for r in &reports { println!("  {}", r); }
    println!("\n{}", engine.book);

    // Market sell sweeping bid levels
    println!("▸ Market SELL for 25\n");
    let reports = engine.submit(Command::PlaceOrder {
        client_order_id: 101,
        side: Side::Sell,
        order_type: OrderType::Market,
        price: None,
        qty: 25,
    });
    for r in &reports { println!("  {}", r); }
    println!("\n{}", engine.book);

    // Cancel
    println!("▸ Cancel order ID 4\n");
    let reports = engine.submit(Command::CancelOrder { order_id: 4 });
    for r in &reports { println!("  {}", r); }
    println!("\n{}", engine.book);

    // Replace
    println!("▸ Replace order ID 8 → price=10150, qty=30\n");
    let reports = engine.submit(Command::ReplaceOrder {
        order_id: 8,
        new_price: 10150,
        new_qty: 30,
    });
    for r in &reports { println!("  {}", r); }
    println!("\n{}", engine.book);

    // Exhaust liquidity
    println!("▸ Market BUY for 999 (exhausts ask side)\n");
    let reports = engine.submit(Command::PlaceOrder {
        client_order_id: 200,
        side: Side::Buy,
        order_type: OrderType::Market,
        price: None,
        qty: 999,
    });
    for r in &reports { println!("  {}", r); }
    println!("\n{}", engine.book);

    // Cancel non-existent
    println!("▸ Cancel non-existent order ID 9999\n");
    let reports = engine.submit(Command::CancelOrder { order_id: 9999 });
    for r in &reports { println!("  {}", r); }

    // Zero qty rejection
    println!("\n▸ Place order with qty=0\n");
    let reports = engine.submit(Command::PlaceOrder {
        client_order_id: 300,
        side: Side::Buy,
        order_type: OrderType::Limit,
        price: Some(10000),
        qty: 0,
    });
    for r in &reports { println!("  {}", r); }

    // Determinism verification
    println!("\n▸ Verifying determinism via journal replay\n");
    let replayed = Engine::replay_from_journal(&engine.journal);
    println!("  Journal entries: {}", engine.journal.len());
    println!("  Determinism:     {}", if engine.verify_determinism() { "PASS ✓" } else { "FAIL ✗" });
    println!("  Live best bid:     {:?}", engine.book.best_bid());
    println!("  Replayed best bid: {:?}", replayed.book.best_bid());
    println!("  Live orders:       {}", engine.book.total_order_count());
    println!("  Replayed orders:   {}", replayed.book.total_order_count());

    // ─── Concurrent Demo ────────────────────────────────────────────
    println!("\n═══════════════════════════════════════════════════");
    println!("  Concurrent Intake (MPSC) — Demo");
    println!("═══════════════════════════════════════════════════\n");

    use std::thread;

    let (handle, join_handle) = spawn_engine_recoverable();

    // Thread 1: buyers
    let hb = handle.clone();
    let t1 = thread::spawn(move || {
        for i in 0..5 {
            let reports = hb
                .submit(Command::PlaceOrder {
                    client_order_id: 500 + i,
                    side: Side::Buy,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 10,
                })
                .unwrap();
            for r in &reports {
                println!("  [buyer]  {}", r);
            }
        }
    });

    // Thread 2: sellers
    let hs = handle.clone();
    let t2 = thread::spawn(move || {
        for i in 0..5 {
            let reports = hs
                .submit(Command::PlaceOrder {
                    client_order_id: 600 + i,
                    side: Side::Sell,
                    order_type: OrderType::Limit,
                    price: Some(10_000),
                    qty: 10,
                })
                .unwrap();
            for r in &reports {
                println!("  [seller] {}", r);
            }
        }
    });

    t1.join().unwrap();
    t2.join().unwrap();

    // Shut down the engine by dropping the last handle.
    drop(handle);
    let recovered = join_handle.join().unwrap();

    println!("\n▸ Recovered engine after shutdown\n");
    println!("  Journal entries: {}", recovered.journal.len());
    println!("  Book orders:     {}", recovered.book.total_order_count());
    println!(
        "  Determinism:     {}",
        if recovered.verify_determinism() {
            "PASS ✓"
        } else {
            "FAIL ✗"
        }
    );

    println!("\n═══════════════════════════════════════════════════");
    println!("  Demo complete.");
    println!("═══════════════════════════════════════════════════");
}
