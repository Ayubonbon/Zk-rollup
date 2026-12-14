//! Demo runner. Run with:  cargo run --release
//! Part 1: a small readable walkthrough (deposit -> orders -> match -> settle -> cancel).
//! Part 2: a stress test with random actions and the conservation check.
use matching_engine::sim::{initial_deposits, random_actions};
use matching_engine::*;
use std::time::Instant;

fn name(id: AccountId) -> &'static str {
    match id {
        1 => "Alice",
        2 => "Bob",
        3 => "Carol",
        _ => "?",
    }
}

fn print_balances(e: &Engine) {
    println!("    {:<6} {:>10} {:>11} {:>11} {:>12}", "", "SOL free", "SOL locked", "USDC free", "USDC locked");
    for (id, b) in e.accounts() {
        println!(
            "    {:<6} {:>10} {:>11} {:>11} {:>12}",
            name(*id), b.base_free, b.base_locked, b.quote_free, b.quote_locked
        );
    }
}

fn print_book(e: &Engine) {
    let bids = e.bids();
    let asks = e.asks();
    println!("    Bids (buyers waiting):");
    if bids.is_empty() { println!("      (none)"); }
    for o in bids { println!("      #{} {} wants {} SOL @ {}", o.id, name(o.account), o.qty, o.price); }
    println!("    Asks (sellers waiting):");
    if asks.is_empty() { println!("      (none)"); }
    for o in asks { println!("      #{} {} sells {} SOL @ {}", o.id, name(o.account), o.qty, o.price); }
}

fn step(e: &mut Engine, title: &str, actions: &[Action]) {
    println!("\n== {title}");
    let r = process_batch(e, actions);
    for t in &r.trades {
        println!(
            "    TRADE  {} bought {} SOL from {} at {} USDC each",
            name(t.buyer), t.qty, name(t.seller), t.price
        );
    }
    for (i, err) in &r.rejected {
        println!("    REFUSED action #{i}: {err}");
    }
    println!("    state root: {}...  ->  {}...", &hex(&r.old_root)[..12], &hex(&r.new_root)[..12]);
}

fn conservation(e: &Engine) {
    match e.check_invariants() {
        Ok(()) => println!(
            "    Conservation check: PASS  (SOL total {} = deposited, USDC total {} = deposited)",
            e.supply(Asset::Base), e.supply(Asset::Quote)
        ),
        Err(m) => println!("    Conservation check: FAIL  {m}"),
    }
}

fn walkthrough() {
    println!("==================== PART 1: WALKTHROUGH ====================");
    let mut e = Engine::new();
    step(&mut e, "1. Deposits: Alice 10 SOL, Bob 1000 USDC, Carol 5 SOL + 600 USDC", &[
        Action::Deposit { account: 1, asset: Asset::Base, amount: 10 },
        Action::Deposit { account: 2, asset: Asset::Quote, amount: 1000 },
        Action::Deposit { account: 3, asset: Asset::Base, amount: 5 },
        Action::Deposit { account: 3, asset: Asset::Quote, amount: 600 },
    ]);
    print_balances(&e);
    conservation(&e);

    step(&mut e, "2. Alice sells 5 SOL @ 100, Carol sells 3 SOL @ 99 (funds get LOCKED)", &[
        Action::Place { account: 1, side: Side::Sell, price: 100, qty: 5 },
        Action::Place { account: 3, side: Side::Sell, price: 99, qty: 3 },
    ]);
    print_balances(&e);
    print_book(&e);

    step(&mut e, "3. Bob buys 6 SOL, willing to pay up to 101 (locks 606 USDC)", &[
        Action::Place { account: 2, side: Side::Buy, price: 101, qty: 6 },
    ]);
    println!("    Bob locked 6 x 101 = 606 but paid 3x99 + 3x100 = 597, so 9 USDC were refunded.");
    print_balances(&e);
    print_book(&e);
    conservation(&e);

    step(&mut e, "4. Carol bids for 4 SOL @ 98 (rests in the book), then changes her mind", &[
        Action::Place { account: 3, side: Side::Buy, price: 98, qty: 4 },
    ]);
    print_balances(&e);
    step(&mut e, "5. Carol cancels order #4 -> locked USDC returns to free", &[
        Action::Cancel { account: 3, order: 4 },
    ]);
    print_balances(&e);

    step(&mut e, "6. Bad requests are refused and change nothing", &[
        Action::Place { account: 2, side: Side::Buy, price: 100, qty: 999 },
        Action::Withdraw { account: 1, asset: Asset::Base, amount: 1000 },
        Action::Cancel { account: 2, order: 1 },
    ]);
    conservation(&e);
}

fn stress() {
    println!("\n==================== PART 2: STRESS TEST ====================");
    println!("{:>9} | {:>8} | {:>8} | {:>9} | {:>10} | {:>12} | {}",
        "actions", "trades", "refused", "resting", "time (ms)", "actions/sec", "conservation");
    println!("{}", "-".repeat(86));
    for &n in &[1_000usize, 10_000, 100_000] {
        let mut e = Engine::new();
        let _ = process_batch(&mut e, &initial_deposits(20));
        let actions = random_actions(0x9E3779B97F4A7C15, n, 20);

        let t0 = Instant::now();
        let r = process_batch(&mut e, &actions);
        let dt = t0.elapsed();

        // determinism: a second engine must reach the exact same state root
        let mut e2 = Engine::new();
        let _ = process_batch(&mut e2, &initial_deposits(20));
        let r2 = process_batch(&mut e2, &actions);
        let ok = e.check_invariants().is_ok() && r.new_root == r2.new_root && r.trades == r2.trades;

        println!("{:>9} | {:>8} | {:>8} | {:>9} | {:>10.3} | {:>12.0} | {}",
            n, r.trades.len(), r.rejected.len(), e.resting_orders(),
            dt.as_secs_f64() * 1e3, n as f64 / dt.as_secs_f64(),
            if ok { "PASS (deterministic)" } else { "FAIL" });
    }
    println!("\nPASS = money conserved, locked funds match open orders, book never crossed,\n       and two independent runs produced the identical state root.");
}

fn main() {
    walkthrough();
    stress();
}
