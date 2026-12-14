//! The engine: accounts with balances + an order book with price-time priority.
//!
//! Money flow in one picture:
//!   deposit  -> free
//!   place    -> free becomes locked (reserve)   [buy locks Quote, sell locks Base]
//!   trade    -> locked is released and swapped between buyer and seller (settle)
//!   cancel   -> locked goes back to free
//!   withdraw -> free leaves the system
//! Nothing is ever created or destroyed except by deposit and withdraw.
use crate::types::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Default)]
pub struct Engine {
    accounts: BTreeMap<AccountId, Balance>,
    bids: BTreeMap<u64, VecDeque<Order>>, // best bid = highest price
    asks: BTreeMap<u64, VecDeque<Order>>, // best ask = lowest price
    index: BTreeMap<OrderId, (Side, u64)>, // order id -> (side, price) for fast cancel
    next_order_id: OrderId,
    // Total amount that has entered the system (deposits minus withdrawals), per asset.
    // The conservation check compares every balance against these.
    supply_base: u64,
    supply_quote: u64,
}

impl Engine {
    pub fn new() -> Self {
        Self { next_order_id: 1, ..Default::default() }
    }

    // ---------------------------------------------------------------- reads
    pub fn balance(&self, account: AccountId) -> Option<Balance> {
        self.accounts.get(&account).copied()
    }
    pub fn supply(&self, asset: Asset) -> u64 {
        match asset {
            Asset::Base => self.supply_base,
            Asset::Quote => self.supply_quote,
        }
    }
    pub fn accounts(&self) -> impl Iterator<Item = (&AccountId, &Balance)> {
        self.accounts.iter()
    }
    /// Bids from best (highest price) to worst.
    pub fn bids(&self) -> Vec<Order> {
        self.bids.iter().rev().flat_map(|(_, q)| q.iter().copied()).collect()
    }
    /// Asks from best (lowest price) to worst.
    pub fn asks(&self) -> Vec<Order> {
        self.asks.iter().flat_map(|(_, q)| q.iter().copied()).collect()
    }
    pub fn resting_orders(&self) -> usize {
        self.index.len()
    }

    // ------------------------------------------------------- deposit/withdraw
    pub fn deposit(&mut self, account: AccountId, asset: Asset, amount: u64) -> Result<(), EngineError> {
        if amount == 0 {
            return Err(EngineError::ZeroAmount);
        }
        let new_supply = self.supply(asset).checked_add(amount).ok_or(EngineError::Overflow)?;
        let b = self.accounts.entry(account).or_default();
        // Cannot overflow: a balance is never larger than the total supply, which we just checked.
        match asset {
            Asset::Base => {
                b.base_free += amount;
                self.supply_base = new_supply;
            }
            Asset::Quote => {
                b.quote_free += amount;
                self.supply_quote = new_supply;
            }
        }
        Ok(())
    }

    pub fn withdraw(&mut self, account: AccountId, asset: Asset, amount: u64) -> Result<(), EngineError> {
        if amount == 0 {
            return Err(EngineError::ZeroAmount);
        }
        let b = self.accounts.get_mut(&account).ok_or(EngineError::UnknownAccount)?;
        match asset {
            Asset::Base => {
                b.base_free = b.base_free.checked_sub(amount).ok_or(EngineError::InsufficientFunds)?;
                self.supply_base -= amount;
            }
            Asset::Quote => {
                b.quote_free = b.quote_free.checked_sub(amount).ok_or(EngineError::InsufficientFunds)?;
                self.supply_quote -= amount;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------- orders
    /// Place a limit order. Reserves funds, matches, settles trades, rests any remainder.
    /// On error nothing has changed.
    pub fn place(
        &mut self,
        account: AccountId,
        side: Side,
        price: u64,
        qty: u64,
    ) -> Result<(OrderId, Vec<Trade>), EngineError> {
        if price == 0 || qty == 0 {
            return Err(EngineError::ZeroAmount);
        }
        let next_id = self.next_order_id.checked_add(1).ok_or(EngineError::Overflow)?;
        let mut b = *self.accounts.get(&account).ok_or(EngineError::UnknownAccount)?;

        // 1) RESERVE: move the needed funds from free to locked.
        match side {
            Side::Buy => {
                let cost = price.checked_mul(qty).ok_or(EngineError::Overflow)?;
                b.quote_free = b.quote_free.checked_sub(cost).ok_or(EngineError::InsufficientFunds)?;
                b.quote_locked += cost; // cannot overflow: free+locked <= supply
            }
            Side::Sell => {
                b.base_free = b.base_free.checked_sub(qty).ok_or(EngineError::InsufficientFunds)?;
                b.base_locked += qty;
            }
        }
        // All checks passed. From here on nothing can fail.
        self.accounts.insert(account, b);
        let id = self.next_order_id;
        self.next_order_id = next_id;

        // 2) MATCH against the opposite side of the book.
        let mut order = Order { id, account, side, price, qty };
        let trades = self.match_order(&mut order);

        // 3) SETTLE every trade (swap the locked funds).
        for t in &trades {
            self.settle(t);
        }

        // 4) REST whatever is left (its funds stay locked).
        if order.qty > 0 {
            let book = match side {
                Side::Buy => &mut self.bids,
                Side::Sell => &mut self.asks,
            };
            book.entry(price).or_default().push_back(order);
            self.index.insert(id, (side, price));
        }
        Ok((id, trades))
    }

    /// Cancel a resting order and give its reserved funds back to the owner.
    pub fn cancel(&mut self, account: AccountId, order_id: OrderId) -> Result<Order, EngineError> {
        let (side, price) = *self.index.get(&order_id).ok_or(EngineError::OrderNotFound)?;
        let book = match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        };
        let level = book.get_mut(&price).expect("index and book agree");
        let pos = level.iter().position(|o| o.id == order_id).expect("index and book agree");
        if level[pos].account != account {
            return Err(EngineError::NotOrderOwner);
        }
        let order = level.remove(pos).expect("position is valid");
        if level.is_empty() {
            book.remove(&price);
        }
        self.index.remove(&order_id);

        let b = self.accounts.get_mut(&account).expect("order owner exists");
        match side {
            Side::Buy => {
                let amount = price * order.qty; // was checked when the order was placed
                b.quote_locked -= amount;
                b.quote_free += amount;
            }
            Side::Sell => {
                b.base_locked -= order.qty;
                b.base_free += order.qty;
            }
        }
        Ok(order)
    }

    /// Run one action. Used by batches.
    pub fn apply(&mut self, action: &Action) -> Result<Vec<Trade>, EngineError> {
        match *action {
            Action::Deposit { account, asset, amount } => self.deposit(account, asset, amount).map(|_| vec![]),
            Action::Withdraw { account, asset, amount } => self.withdraw(account, asset, amount).map(|_| vec![]),
            Action::Place { account, side, price, qty } => self.place(account, side, price, qty).map(|(_, t)| t),
            Action::Cancel { account, order } => self.cancel(account, order).map(|_| vec![]),
        }
    }

    // ----------------------------------------------------------- internals
    fn match_order(&mut self, o: &mut Order) -> Vec<Trade> {
        let mut trades = Vec::new();
        while o.qty > 0 {
            let best = match o.side {
                Side::Buy => self.asks.keys().next().copied(),
                Side::Sell => self.bids.keys().next_back().copied(),
            };
            let Some(px) = best else { break };
            let crosses = match o.side {
                Side::Buy => px <= o.price,
                Side::Sell => px >= o.price,
            };
            if !crosses {
                break;
            }
            let book = match o.side {
                Side::Buy => &mut self.asks,
                Side::Sell => &mut self.bids,
            };
            let level = book.get_mut(&px).expect("level exists");
            while o.qty > 0 {
                let Some(rest) = level.front_mut() else { break };
                let q = o.qty.min(rest.qty);
                let (buy_order, sell_order, buyer, seller, buyer_limit) = match o.side {
                    Side::Buy => (o.id, rest.id, o.account, rest.account, o.price),
                    Side::Sell => (rest.id, o.id, rest.account, o.account, rest.price),
                };
                trades.push(Trade { buy_order, sell_order, buyer, seller, price: px, qty: q, buyer_limit });
                o.qty -= q;
                rest.qty -= q;
                if rest.qty == 0 {
                    let done = level.pop_front().expect("front exists");
                    self.index.remove(&done.id);
                }
            }
            if level.is_empty() {
                book.remove(&px);
            }
        }
        trades
    }

    /// Swap the locked funds for one trade.
    /// These subtractions cannot fail because the funds were locked when the orders were placed.
    fn settle(&mut self, t: &Trade) {
        let cost = t.price * t.qty; // what the buyer really pays
        let reserved = t.buyer_limit * t.qty; // what the buyer had locked for this quantity
        let refund = reserved - cost; // price improvement goes back to the buyer

        let buyer = self.accounts.get_mut(&t.buyer).expect("buyer exists");
        buyer.quote_locked -= reserved;
        buyer.quote_free += refund;
        buyer.base_free += t.qty;

        let seller = self.accounts.get_mut(&t.seller).expect("seller exists");
        seller.base_locked -= t.qty;
        seller.quote_free += cost;
    }

    // ------------------------------------------------------- commitment
    /// State root: a SHA-256 fingerprint of ALL state (balances, both books, next order id).
    /// If anything changes, even by 1, the root changes completely.
    pub fn root(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"accounts");
        for (id, b) in &self.accounts {
            h.update(id.to_le_bytes());
            h.update(b.base_free.to_le_bytes());
            h.update(b.base_locked.to_le_bytes());
            h.update(b.quote_free.to_le_bytes());
            h.update(b.quote_locked.to_le_bytes());
        }
        h.update(b"bids");
        for o in self.bids() {
            h.update(o.price.to_le_bytes());
            h.update(o.id.to_le_bytes());
            h.update(o.account.to_le_bytes());
            h.update(o.qty.to_le_bytes());
        }
        h.update(b"asks");
        for o in self.asks() {
            h.update(o.price.to_le_bytes());
            h.update(o.id.to_le_bytes());
            h.update(o.account.to_le_bytes());
            h.update(o.qty.to_le_bytes());
        }
        h.update(b"next");
        h.update(self.next_order_id.to_le_bytes());
        h.finalize().into()
    }

    // ------------------------------------------------------- invariants
    /// The conservation check. Returns Ok(()) if the books are consistent.
    ///  1. Per asset: sum of every account's (free + locked) == supply (deposits - withdrawals).
    ///  2. Each account's locked funds == exactly what its resting orders reserve.
    ///  3. The book is never crossed and has no empty levels or zero-quantity orders.
    ///  4. The id index matches the book.
    pub fn check_invariants(&self) -> Result<(), String> {
        let (mut sum_base, mut sum_quote) = (0u128, 0u128);
        for b in self.accounts.values() {
            sum_base += b.base_free as u128 + b.base_locked as u128;
            sum_quote += b.quote_free as u128 + b.quote_locked as u128;
        }
        if sum_base != self.supply_base as u128 {
            return Err(format!("base not conserved: balances {} != supply {}", sum_base, self.supply_base));
        }
        if sum_quote != self.supply_quote as u128 {
            return Err(format!("quote not conserved: balances {} != supply {}", sum_quote, self.supply_quote));
        }

        let mut want: BTreeMap<AccountId, (u128, u128)> = BTreeMap::new(); // (base_locked, quote_locked)
        let mut count = 0usize;
        for (price, level) in &self.bids {
            if level.is_empty() {
                return Err("empty bid level".into());
            }
            for o in level {
                if o.qty == 0 || o.side != Side::Buy || o.price != *price {
                    return Err(format!("bad bid order {}", o.id));
                }
                want.entry(o.account).or_default().1 += o.price as u128 * o.qty as u128;
                if self.index.get(&o.id) != Some(&(Side::Buy, *price)) {
                    return Err(format!("index mismatch for order {}", o.id));
                }
                count += 1;
            }
        }
        for (price, level) in &self.asks {
            if level.is_empty() {
                return Err("empty ask level".into());
            }
            for o in level {
                if o.qty == 0 || o.side != Side::Sell || o.price != *price {
                    return Err(format!("bad ask order {}", o.id));
                }
                want.entry(o.account).or_default().0 += o.qty as u128;
                if self.index.get(&o.id) != Some(&(Side::Sell, *price)) {
                    return Err(format!("index mismatch for order {}", o.id));
                }
                count += 1;
            }
        }
        if count != self.index.len() {
            return Err("index has stale entries".into());
        }
        for (id, b) in &self.accounts {
            let (wb, wq) = want.get(id).copied().unwrap_or((0, 0));
            if b.base_locked as u128 != wb || b.quote_locked as u128 != wq {
                return Err(format!(
                    "account {id}: locked ({}, {}) != reserved by resting orders ({wb}, {wq})",
                    b.base_locked, b.quote_locked
                ));
            }
        }
        if let (Some(bb), Some(ba)) = (self.bids.keys().next_back(), self.asks.keys().next()) {
            if bb >= ba {
                return Err(format!("book is crossed: best bid {bb} >= best ask {ba}"));
            }
        }
        Ok(())
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn funded() -> Engine {
        // account 1 = Alice, 2 = Bob, 3 = Carol
        let mut e = Engine::new();
        for a in 1..=3 {
            e.deposit(a, Asset::Base, 100).unwrap();
            e.deposit(a, Asset::Quote, 10_000).unwrap();
        }
        e
    }

    #[test]
    fn deposit_and_withdraw_change_supply() {
        let mut e = Engine::new();
        e.deposit(1, Asset::Quote, 500).unwrap();
        assert_eq!(e.supply(Asset::Quote), 500);
        e.withdraw(1, Asset::Quote, 200).unwrap();
        assert_eq!(e.supply(Asset::Quote), 300);
        assert_eq!(e.balance(1).unwrap().quote_free, 300);
        assert_eq!(e.withdraw(1, Asset::Quote, 301), Err(EngineError::InsufficientFunds));
        assert_eq!(e.withdraw(9, Asset::Quote, 1), Err(EngineError::UnknownAccount));
        assert_eq!(e.deposit(1, Asset::Base, 0), Err(EngineError::ZeroAmount));
        e.check_invariants().unwrap();
    }

    #[test]
    fn placing_orders_reserves_funds() {
        let mut e = funded();
        e.place(1, Side::Buy, 100, 5).unwrap(); // locks 500 quote
        e.place(2, Side::Sell, 120, 7).unwrap(); // locks 7 base
        let a = e.balance(1).unwrap();
        assert_eq!((a.quote_free, a.quote_locked), (9_500, 500));
        let b = e.balance(2).unwrap();
        assert_eq!((b.base_free, b.base_locked), (93, 7));
        assert_eq!(e.resting_orders(), 2);
        e.check_invariants().unwrap();
    }

    #[test]
    fn insufficient_funds_changes_nothing() {
        let mut e = funded();
        let before = e.root();
        assert_eq!(e.place(1, Side::Buy, 100, 101).unwrap_err(), EngineError::InsufficientFunds); // needs 10,100
        assert_eq!(e.place(1, Side::Sell, 100, 101).unwrap_err(), EngineError::InsufficientFunds); // has 100 base
        assert_eq!(e.place(9, Side::Buy, 1, 1).unwrap_err(), EngineError::UnknownAccount);
        assert_eq!(e.place(1, Side::Buy, 0, 1).unwrap_err(), EngineError::ZeroAmount);
        assert_eq!(e.root(), before);
    }

    #[test]
    fn full_match_settles_exactly() {
        let mut e = funded();
        e.place(2, Side::Sell, 100, 5).unwrap(); // Bob sells 5 @ 100
        let (_, trades) = e.place(1, Side::Buy, 100, 5).unwrap(); // Alice buys 5 @ 100
        assert_eq!(trades.len(), 1);
        assert_eq!((trades[0].price, trades[0].qty), (100, 5));
        let alice = e.balance(1).unwrap();
        assert_eq!(alice, Balance { base_free: 105, base_locked: 0, quote_free: 9_500, quote_locked: 0 });
        let bob = e.balance(2).unwrap();
        assert_eq!(bob, Balance { base_free: 95, base_locked: 0, quote_free: 10_500, quote_locked: 0 });
        assert_eq!(e.resting_orders(), 0);
        e.check_invariants().unwrap();
    }

    #[test]
    fn price_improvement_is_refunded() {
        let mut e = funded();
        e.place(2, Side::Sell, 99, 3).unwrap();
        e.place(3, Side::Sell, 100, 3).unwrap();
        // Alice is willing to pay up to 101, reserves 606, but only pays 3*99 + 3*100 = 597.
        let (_, trades) = e.place(1, Side::Buy, 101, 6).unwrap();
        assert_eq!(trades.len(), 2);
        let alice = e.balance(1).unwrap();
        assert_eq!(alice.quote_free, 10_000 - 597);
        assert_eq!(alice.quote_locked, 0);
        assert_eq!(alice.base_free, 106);
        e.check_invariants().unwrap();
    }

    #[test]
    fn partial_fill_rests_remainder_with_funds_locked() {
        let mut e = funded();
        e.place(2, Side::Sell, 100, 2).unwrap();
        let (_, trades) = e.place(1, Side::Buy, 100, 5).unwrap();
        assert_eq!(trades.len(), 1);
        let alice = e.balance(1).unwrap();
        assert_eq!(alice.quote_locked, 300); // 3 units still waiting @ 100
        assert_eq!(e.bids().len(), 1);
        assert_eq!(e.bids()[0].qty, 3);
        e.check_invariants().unwrap();
    }

    #[test]
    fn time_priority_inside_a_price_level() {
        let mut e = funded();
        let (first, _) = e.place(1, Side::Sell, 100, 3).unwrap();
        let (second, _) = e.place(2, Side::Sell, 100, 3).unwrap();
        let (_, trades) = e.place(3, Side::Buy, 100, 4).unwrap();
        assert_eq!(trades[0].sell_order, first);
        assert_eq!(trades[1].sell_order, second);
        assert_eq!(trades[1].qty, 1);
        e.check_invariants().unwrap();
    }

    #[test]
    fn cancel_releases_locked_funds_and_checks_owner() {
        let mut e = funded();
        let (id, _) = e.place(1, Side::Buy, 100, 5).unwrap();
        assert_eq!(e.cancel(2, id).unwrap_err(), EngineError::NotOrderOwner);
        e.cancel(1, id).unwrap();
        assert_eq!(e.balance(1).unwrap().quote_locked, 0);
        assert_eq!(e.balance(1).unwrap().quote_free, 10_000);
        assert_eq!(e.cancel(1, id).unwrap_err(), EngineError::OrderNotFound);
        e.check_invariants().unwrap();
    }

    #[test]
    fn trading_with_yourself_still_conserves() {
        let mut e = funded();
        e.place(1, Side::Sell, 100, 5).unwrap();
        e.place(1, Side::Buy, 100, 5).unwrap();
        let a = e.balance(1).unwrap();
        assert_eq!((a.base_free, a.quote_free, a.base_locked, a.quote_locked), (100, 10_000, 0, 0));
        e.check_invariants().unwrap();
    }

    #[test]
    fn root_is_deterministic_and_sensitive() {
        let build = |qty| {
            let mut e = funded();
            e.place(1, Side::Buy, 100, qty).unwrap();
            e.root()
        };
        assert_eq!(build(5), build(5));
        assert_ne!(build(5), build(6));
    }
}
