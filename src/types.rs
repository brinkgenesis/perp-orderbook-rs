//! All monetary values use u64 fixed-point ticks. Never f64 — it breaks determinism.

pub type Price = u64;
pub type Qty = u64;
pub type OrderId = u64;
pub type SeqNum = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Buy,
    Sell,
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Side::Buy => write!(f, "Buy"),
            Side::Sell => write!(f, "Sell"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrderType {
    Limit,
    /// IOC: fills what it can, cancels the rest. Never rests on the book.
    Market,
}
