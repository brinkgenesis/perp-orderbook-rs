use std::collections::{HashMap, VecDeque};

use crate::order::Order;
use crate::types::*;

/// FIFO queue of orders at a single price. `VecDeque` for O(1) pop_front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceLevel {
    pub price: Price,
    pub orders: VecDeque<Order>,
    pub total_qty: Qty, // cached aggregate
}

impl PriceLevel {
    pub fn new(price: Price) -> Self {
        Self {
            price,
            orders: VecDeque::new(),
            total_qty: 0,
        }
    }

    pub fn push_order(&mut self, order: Order) {
        self.total_qty += order.remaining_qty;
        self.orders.push_back(order);
    }

    /// O(n) scan — acceptable because levels are typically small.
    pub fn remove_order(&mut self, order_id: OrderId) -> Option<Order> {
        if let Some(pos) = self.orders.iter().position(|o| o.id == order_id) {
            let order = self.orders.remove(pos).unwrap();
            self.total_qty = self
                .total_qty
                .checked_sub(order.remaining_qty)
                .expect("BUG: total_qty underflow in PriceLevel::remove_order");
            Some(order)
        } else {
            None
        }
    }

    pub fn front_mut(&mut self) -> Option<&mut Order> {
        self.orders.front_mut()
    }

    pub fn pop_front(&mut self) -> Option<Order> {
        self.orders.pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
    }

    pub fn order_count(&self) -> usize {
        self.orders.len()
    }
}

/// Single-market order book.
///
/// - `bids`: sorted descending (best bid = `bids[0]`)
/// - `asks`: sorted ascending  (best ask = `asks[0]`)
///
/// Price level lookup via binary search over sorted `Vec` —
/// cache-friendly for the typical 10s–100s of active levels.
#[derive(Debug, Clone)]
pub struct OrderBook {
    pub bids: Vec<PriceLevel>,
    pub asks: Vec<PriceLevel>,
    /// O(1) cancel/replace lookup. Only point-accessed — never iterated
    /// in order-dependent ways, so HashMap's random iteration is safe.
    pub order_index: HashMap<OrderId, (Side, Price)>,
    next_order_id: OrderId,
    /// Sole source of monotonic sequence numbers in the system.
    /// The journal has no counter — it receives seq numbers from here.
    pub next_seq: SeqNum,
}

impl OrderBook {
    pub fn new() -> Self {
        Self {
            bids: Vec::new(),
            asks: Vec::new(),
            order_index: HashMap::new(),
            next_order_id: 1,
            next_seq: 1,
        }
    }

    pub fn next_order_id(&mut self) -> OrderId {
        let id = self.next_order_id;
        self.next_order_id += 1;
        id
    }

    pub fn next_seq(&mut self) -> SeqNum {
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }

    // ── Level lookup (binary search) ──────────────────────────────────

    fn find_bid_level(&self, price: Price) -> Result<usize, usize> {
        self.bids
            .binary_search_by(|level| price.cmp(&level.price))
    }

    fn get_or_create_bid_level(&mut self, price: Price) -> &mut PriceLevel {
        match self.find_bid_level(price) {
            Ok(idx) => &mut self.bids[idx],
            Err(idx) => {
                self.bids.insert(idx, PriceLevel::new(price));
                &mut self.bids[idx]
            }
        }
    }

    fn find_ask_level(&self, price: Price) -> Result<usize, usize> {
        self.asks
            .binary_search_by(|level| level.price.cmp(&price))
    }

    fn get_or_create_ask_level(&mut self, price: Price) -> &mut PriceLevel {
        match self.find_ask_level(price) {
            Ok(idx) => &mut self.asks[idx],
            Err(idx) => {
                self.asks.insert(idx, PriceLevel::new(price));
                &mut self.asks[idx]
            }
        }
    }

    // ── Mutations ─────────────────────────────────────────────────────

    pub fn insert_order(&mut self, order: Order) {
        let side = order.side;
        let price = order.price;
        let id = order.id;

        match side {
            Side::Buy => self.get_or_create_bid_level(price).push_order(order),
            Side::Sell => self.get_or_create_ask_level(price).push_order(order),
        }

        self.order_index.insert(id, (side, price));
    }

    pub fn remove_order(&mut self, order_id: OrderId) -> Option<Order> {
        let (side, price) = self.order_index.remove(&order_id)?;

        let levels = match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        };

        // Inlined binary search to avoid borrow conflicts with `self`.
        let find_result = match side {
            Side::Buy => levels.binary_search_by(|level| price.cmp(&level.price)),
            Side::Sell => levels.binary_search_by(|level| level.price.cmp(&price)),
        };

        if let Ok(level_idx) = find_result {
            let order = levels[level_idx].remove_order(order_id);
            if levels[level_idx].is_empty() {
                levels.remove(level_idx);
            }
            order
        } else {
            None
        }
    }

    pub fn has_order(&self, order_id: OrderId) -> bool {
        self.order_index.contains_key(&order_id)
    }

    // ── Queries ───────────────────────────────────────────────────────

    pub fn best_bid(&self) -> Option<Price> {
        self.bids.first().map(|l| l.price)
    }

    pub fn best_ask(&self) -> Option<Price> {
        self.asks.first().map(|l| l.price)
    }

    pub fn spread(&self) -> Option<i64> {
        match (self.best_bid(), self.best_ask()) {
            (Some(bid), Some(ask)) => Some(ask as i64 - bid as i64),
            _ => None,
        }
    }

    pub fn total_order_count(&self) -> usize {
        self.order_index.len()
    }

    pub fn top_bids(&self, n: usize) -> Vec<(Price, Qty, usize)> {
        self.bids
            .iter()
            .take(n)
            .map(|l| (l.price, l.total_qty, l.order_count()))
            .collect()
    }

    pub fn top_asks(&self, n: usize) -> Vec<(Price, Qty, usize)> {
        self.asks
            .iter()
            .take(n)
            .map(|l| (l.price, l.total_qty, l.order_count()))
            .collect()
    }

    // ── Invariant checking (zero cost in release) ─────────────────────

    pub fn debug_assert_invariants(&self) {
        for w in self.bids.windows(2) {
            debug_assert!(w[0].price > w[1].price, "Bids not descending");
        }
        for w in self.asks.windows(2) {
            debug_assert!(w[0].price < w[1].price, "Asks not ascending");
        }
        if let (Some(bid), Some(ask)) = (self.best_bid(), self.best_ask()) {
            debug_assert!(bid < ask, "Book crossed: bid={} >= ask={}", bid, ask);
        }
        for level in self.bids.iter().chain(self.asks.iter()) {
            debug_assert!(!level.is_empty(), "Empty level at price={}", level.price);
            let actual: Qty = level.orders.iter().map(|o| o.remaining_qty).sum();
            debug_assert!(
                level.total_qty == actual,
                "total_qty mismatch at price={}: {} != {}",
                level.price, level.total_qty, actual
            );
        }
        let mut orders_in_levels = 0_usize;
        for (side_levels, expected_side) in
            [(&self.bids, Side::Buy), (&self.asks, Side::Sell)]
        {
            for level in side_levels {
                for order in &level.orders {
                    orders_in_levels += 1;
                    debug_assert!(
                        self.order_index.get(&order.id) == Some(&(expected_side, level.price)),
                        "order_index inconsistent for id={}",
                        order.id
                    );
                }
            }
        }
        debug_assert!(
            self.order_index.len() == orders_in_levels,
            "order_index size {} != orders in levels {}",
            self.order_index.len(), orders_in_levels
        );
    }
}

impl Default for OrderBook {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for OrderBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "╔══════════════════════════════════════╗")?;
        writeln!(f, "║          ORDER BOOK                  ║")?;
        writeln!(f, "╠══════════════════════════════════════╣")?;

        writeln!(f, "║  ASKS (sell side)                    ║")?;
        let asks: Vec<_> = self.top_asks(10);
        for (price, qty, count) in asks.iter().rev() {
            writeln!(f, "║  {:>8} | qty: {:>6} | orders: {:>3} ║", price, qty, count)?;
        }

        writeln!(f, "╠══════════════════════════════════════╣")?;
        if let (Some(bid), Some(ask)) = (self.best_bid(), self.best_ask()) {
            writeln!(f, "║  spread: {}                          ", ask - bid)?;
        }
        writeln!(f, "╠══════════════════════════════════════╣")?;

        writeln!(f, "║  BIDS (buy side)                     ║")?;
        for (price, qty, count) in self.top_bids(10) {
            writeln!(f, "║  {:>8} | qty: {:>6} | orders: {:>3} ║", price, qty, count)?;
        }

        writeln!(f, "╚══════════════════════════════════════╝")?;
        writeln!(
            f,
            "  total orders: {} | bid levels: {} | ask levels: {}",
            self.total_order_count(), self.bids.len(), self.asks.len()
        )?;
        Ok(())
    }
}
