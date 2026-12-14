//! Plain data types shared by the whole engine.
//! Everything is integer-only (no floats) so results are exactly reproducible,
//! which matters later when this code runs inside a zero-knowledge VM.
use std::fmt;

pub type AccountId = u64;
pub type OrderId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

/// Two assets: Base (e.g. SOL) is what is bought/sold, Quote (e.g. USDC) is what it is priced in.
/// A price means "units of Quote per 1 unit of Base".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asset {
    Base,
    Quote,
}

/// A limit order that is resting in the book.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub id: OrderId,
    pub account: AccountId,
    pub side: Side,
    pub price: u64,
    pub qty: u64,
}

/// One match between a buy order and a sell order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trade {
    pub buy_order: OrderId,
    pub sell_order: OrderId,
    pub buyer: AccountId,
    pub seller: AccountId,
    /// Execution price: always the price of the order that was already waiting.
    pub price: u64,
    pub qty: u64,
    /// The buyer's own limit price (needed to refund price improvement).
    pub buyer_limit: u64,
}

/// What an account owns. "Free" can be used or withdrawn; "locked" is reserved by open orders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Balance {
    pub base_free: u64,
    pub base_locked: u64,
    pub quote_free: u64,
    pub quote_locked: u64,
}

/// Everything a user (or the sequencer) can ask the engine to do.
/// A batch is just a list of these. This list is what will be proven later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Deposit { account: AccountId, asset: Asset, amount: u64 },
    Withdraw { account: AccountId, asset: Asset, amount: u64 },
    Place { account: AccountId, side: Side, price: u64, qty: u64 },
    Cancel { account: AccountId, order: OrderId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineError {
    ZeroAmount,
    UnknownAccount,
    InsufficientFunds,
    Overflow,
    OrderNotFound,
    NotOrderOwner,
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            EngineError::ZeroAmount => "amount, price or quantity must be above zero",
            EngineError::UnknownAccount => "unknown account",
            EngineError::InsufficientFunds => "insufficient free balance",
            EngineError::Overflow => "number too large",
            EngineError::OrderNotFound => "order not found",
            EngineError::NotOrderOwner => "order belongs to another account",
        };
        write!(f, "{s}")
    }
}

impl std::error::Error for EngineError {}
