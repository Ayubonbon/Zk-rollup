//! Integration tests: the CONSERVATION property.
//! Random actions (valid and invalid) are thrown at the engine, and after EVERY single action
//! we check that money is never created or destroyed.
use matching_engine::sim::{initial_deposits, random_actions};
use matching_engine::*;

const ACCOUNTS: u64 = 8;

fn funded_engine() -> Engine {
    let mut e = Engine::new();
    for a in initial_deposits(ACCOUNTS) {
        e.apply(&a).unwrap();
    }
    e
}

#[test]
fn conservation_holds_after_every_action() {
    for seed in 0..60u64 {
        let mut e = funded_engine();
        e.check_invariants().unwrap();
        for (i, action) in random_actions(seed, 400, ACCOUNTS).iter().enumerate() {
            let _ = e.apply(action); // invalid actions are refused, that is fine
            if let Err(msg) = e.check_invariants() {
                panic!("seed {seed}, action #{i} ({action:?}): {msg}");
            }
        }
    }
}

#[test]
fn total_supply_changes_only_by_deposit_and_withdraw() {
    let mut e = funded_engine();
    let base0 = e.supply(Asset::Base);
    let quote0 = e.supply(Asset::Quote);
    // Only orders and cancels: supply must not move at all.
    for a in random_actions(7, 500, ACCOUNTS)
        .into_iter()
        .filter(|a| matches!(a, Action::Place { .. } | Action::Cancel { .. }))
    {
        let _ = e.apply(&a);
    }
    assert_eq!(e.supply(Asset::Base), base0);
    assert_eq!(e.supply(Asset::Quote), quote0);
    e.check_invariants().unwrap();
}

#[test]
fn same_batch_gives_same_root_and_trades() {
    let actions = random_actions(99, 2_000, ACCOUNTS);
    let (mut a, mut b) = (funded_engine(), funded_engine());
    let ra = process_batch(&mut a, &actions);
    let rb = process_batch(&mut b, &actions);
    assert_eq!(ra.old_root, rb.old_root);
    assert_eq!(ra.new_root, rb.new_root);
    assert_eq!(ra.trades, rb.trades);
    assert_eq!(ra.rejected, rb.rejected);
    assert_ne!(ra.old_root, ra.new_root);
}

#[test]
fn rejected_actions_leave_the_state_untouched() {
    let mut e = funded_engine();
    let before = e.root();
    let bad = [
        Action::Withdraw { account: 1, asset: Asset::Quote, amount: u64::MAX },
        Action::Place { account: 1, side: Side::Buy, price: u64::MAX, qty: 2 }, // overflow
        Action::Place { account: 99, side: Side::Buy, price: 1, qty: 1 },
        Action::Place { account: 1, side: Side::Sell, price: 10, qty: 0 },
        Action::Cancel { account: 1, order: 12345 },
        Action::Deposit { account: 1, asset: Asset::Base, amount: 0 },
    ];
    let r = process_batch(&mut e, &bad);
    assert_eq!(r.rejected.len(), bad.len());
    assert_eq!(r.old_root, r.new_root);
    assert_eq!(e.root(), before);
}

#[test]
fn changing_any_action_changes_the_new_root() {
    let actions = random_actions(5, 300, ACCOUNTS);
    let mut tampered = actions.clone();
    // alter the first order's quantity by one
    for a in tampered.iter_mut() {
        if let Action::Place { qty, .. } = a {
            *qty += 1;
            break;
        }
    }
    let (mut a, mut b) = (funded_engine(), funded_engine());
    let r1 = process_batch(&mut a, &actions);
    let r2 = process_batch(&mut b, &tampered);
    assert_ne!(r1.new_root, r2.new_root);
}
