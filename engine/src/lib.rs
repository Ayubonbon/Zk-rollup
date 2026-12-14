//! Deterministic order-matching engine with balances.
//! This crate is the part that will later run inside the SP1 zkVM.
pub mod engine;
pub mod sim;
pub mod types;

pub use engine::{hex, Engine};
pub use types::*;

/// The result of running one batch of actions.
pub struct BatchResult {
    pub old_root: [u8; 32],
    pub new_root: [u8; 32],
    pub trades: Vec<Trade>,
    /// (index in the batch, why it was refused). Refused actions change nothing.
    pub rejected: Vec<(usize, EngineError)>,
}

/// THE function that gets proven later:
///   (old state, batch of actions)  ->  (new state root, trades)
/// A refused action is skipped without changing state, so the result is fully deterministic.
pub fn process_batch(engine: &mut Engine, actions: &[Action]) -> BatchResult {
    let old_root = engine.root();
    let mut trades = Vec::new();
    let mut rejected = Vec::new();
    for (i, a) in actions.iter().enumerate() {
        match engine.apply(a) {
            Ok(t) => trades.extend(t),
            Err(e) => rejected.push((i, e)),
        }
    }
    BatchResult { old_root, new_root: engine.root(), trades, rejected }
}
