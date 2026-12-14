//! Tiny deterministic random-action generator, used by the stress test and the tests.
//! (A fixed seed always gives the same actions, on every machine.)
use crate::types::*;

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Accounts 1..=n_accounts each receive a large starting deposit.
pub fn initial_deposits(n_accounts: u64) -> Vec<Action> {
    let mut v = Vec::new();
    for account in 1..=n_accounts {
        v.push(Action::Deposit { account, asset: Asset::Base, amount: 1_000_000_000 });
        v.push(Action::Deposit { account, asset: Asset::Quote, amount: 1_000_000_000_000 });
    }
    v
}

/// A mix of random actions: ~80% orders, ~8% cancels, ~6% deposits, ~6% withdrawals.
/// Some of them are intentionally invalid (zero amounts, unknown orders) to test rejection.
pub fn random_actions(seed: u64, n: usize, n_accounts: u64) -> Vec<Action> {
    let mut r = Rng(seed | 1);
    let mut placed = 0u64;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let account = 1 + r.next() % n_accounts;
        let roll = r.next() % 100;
        let action = if roll < 80 {
            placed += 1;
            Action::Place {
                account,
                side: if r.next() % 2 == 0 { Side::Buy } else { Side::Sell },
                price: 9_900 + r.next() % 201,
                qty: r.next() % 51, // 0 is possible on purpose (gets rejected)
            }
        } else if roll < 88 {
            Action::Cancel { account, order: 1 + r.next() % (placed + 1) }
        } else if roll < 94 {
            let asset = if r.next() % 2 == 0 { Asset::Base } else { Asset::Quote };
            Action::Deposit { account, asset, amount: r.next() % 5_000 }
        } else {
            let asset = if r.next() % 2 == 0 { Asset::Base } else { Asset::Quote };
            Action::Withdraw { account, asset, amount: r.next() % 5_000 }
        };
        out.push(action);
    }
    out
}
