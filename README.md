# Verifiable Off-Chain Order Matching on Solana

Capstone project: match orders **off-chain**, then post only a short **zero-knowledge proof**
and a **state root** (a hash of everything) to Solana, which checks the proof instead of redoing the work.

## Status

| Phase | What | Status |
|---|---|---|
| 1 | Rust matching engine (price-time priority) | Done |
| 1b | Balances: deposit, reserve (lock), settle, cancel, withdraw | Done |
| 1c | Conservation test (money is never created or destroyed) | Done |
| 1d | Web demo of how an order is matched | Done (standalone, in `web/`) |
| 2 | Run the engine inside the SP1 zkVM and prove a batch | Next |
| 3 | Anchor program on Solana that verifies the proof and stores the state root | After that |
| 4 | Connect everything, benchmark proving time / proof size / compute units | Later |

## Folder structure

```
zk-matching/
├── Cargo.toml              Workspace file. Lists the Rust crates (only "engine" for now).
├── .gitignore              Keeps build output and wallet keypairs out of git.
├── README.md               This file.
├── engine/                 THE CORE. A Rust library plus a demo program.
│   ├── Cargo.toml          Crate settings and dependencies (sha2 for hashing).
│   ├── src/
│   │   ├── lib.rs          Public entry point. Contains process_batch(), the function that gets proven later.
│   │   ├── types.rs        Plain data types: Order, Trade, Balance, Action, EngineError.
│   │   ├── engine.rs       The engine itself: balances, order book, matching, settlement,
│   │   │                   state root, conservation check, and the unit tests.
│   │   ├── sim.rs          Deterministic random action generator (for stress tests).
│   │   └── main.rs         Demo program: readable walkthrough + stress test.
│   └── tests/
│       └── conservation.rs Integration tests, including the conservation test.
└── web/                    Visual demo for presentations (open index.html in a browser).
    ├── index.html
    ├── style.css
    └── app.js
```

Folders added in later phases (do not create them yet):
`guest/` (code that runs inside SP1), `host/` (proof generator), `programs/` (Solana/Anchor program).

## Setup (once)

1. Install Rust: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`, then restart the terminal.
2. Install a C linker (Rust needs one):
   - Fedora: `sudo dnf install gcc`
   - Ubuntu / WSL: `sudo apt install build-essential`
   - macOS: `xcode-select --install`
3. Check: `cargo --version` should print a version (1.70 or newer is fine).

## Run it

From the `zk-matching/` folder:

```bash
cargo test              # runs all 15 tests (10 unit + 5 integration)
cargo run --release     # walkthrough + stress test with conservation check
```

Open `web/index.html` by double-clicking it (no server needed).

## How the money works

| Step | What happens |
|---|---|
| deposit | amount goes to **free** balance, and the total supply grows |
| place order | funds move from free to **locked** (buy locks price x qty USDC, sell locks qty SOL) |
| match | the trade happens at the **waiting order's price**; locked funds are swapped between buyer and seller |
| price improvement | if a buyer locked more than the trade cost, the difference returns to free |
| cancel | locked funds return to free |
| withdraw | free funds leave, and the total supply shrinks |

**Conservation rule** (checked by `check_invariants()`): for each asset, the sum of every account's
free + locked equals deposits minus withdrawals. Locked funds must also equal exactly what the open orders reserve.
Trading can move money between accounts but can never create or destroy any.

## The state root

`Engine::root()` hashes all balances, both order books and the next order id with SHA-256.
If anything changes, even by one unit, the whole fingerprint changes. Later, Solana will store only this
32-byte root, and the zero-knowledge proof will say: *"applying this batch to the old root really gives this new root."*

## Glossary

- **zkVM (SP1):** a virtual machine that runs ordinary Rust and produces a proof that it ran correctly.
- **Groth16:** a very small proof format that Solana can verify cheaply.
- **State root:** one hash that stands for the whole state.
- **Sequencer:** the component that collects orders and puts them in a fixed order.

## Known limits 

- Proofs are not generated yet (Phase 2) and nothing is on Solana yet (Phase 3).
- Orders are not signed yet, so anyone can act as any account. Signatures come later.
- The state root is a flat hash, not a Merkle tree (planned upgrade).
- A proof shows the engine ran correctly. It does not make the sequencer's ordering fair.
- Self-trades are allowed (money still conserves).
