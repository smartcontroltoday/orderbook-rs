# orderbook-rs

A limit order book and matching engine for one instrument, written as a Rust library. Orders match by
price first and by arrival time second. Prices and quantities are integers, every operation is tested
against a second, naive implementation, and the speed is measured before and after one optimisation.

It is a single-threaded data structure, not an exchange: no networking, no persistence, no accounts.

## Quick start

Needs Rust 1.100 or later; rustup uses the stable toolchain named in `rust-toolchain.toml`.

```sh
cargo run --example demo   # a scripted session, shown below
cargo test                 # rules, and random operations against the reference model
```

```rust
use orderbook::{Lots, OrderBook, OrderId, Side, Ticks};

let mut book = OrderBook::new();
let mut fills = Vec::new();
book.submit_limit(OrderId(1), Side::Sell, Ticks(101), Lots(5), &mut fills)?;
let outcome = book.submit_limit(OrderId(2), Side::Buy, Ticks(102), Lots(8), &mut fills)?;
// 5 lots trade at 101, the price of the resting order; 3 lots rest at 102.
```

## Example output

`cargo run --example demo` (`#3x6` is order 3 with 6 lots open):

```text
Four resting orders
  ask 102: #1x5
  ask 101: #2x4 #3x6
  bid 99: #4x8

Order 2 gets smaller (keeps its place), order 5 buys 7 at 101
  trade: 3 lots at 101, resting order 2, incoming order 5
  trade: 4 lots at 101, resting order 3, incoming order 5
  filled 7, resting 0, cancelled 0
  ask 102: #1x5
  ask 101: #3x2
  bid 99: #4x8

Order 4 moves from 99 to 102 and trades as a taker, the rest of it rests
  trade: 2 lots at 101, resting order 3, incoming order 4
  trade: 5 lots at 102, resting order 1, incoming order 4
  filled 7, resting 2, cancelled 0
  bid 102: #4x2

A market sell of 10 finds only 2 lots
  trade: 2 lots at 102, resting order 4, incoming order 6
  filled 2, resting 0, cancelled 8

Cancelling order 4 now fails
  error: order 4 is not in the book
```

## Rules

| Situation | What happens |
|---|---|
| Price of a trade | The limit price of the resting order |
| Modify: same price, same or lower quantity | Keeps its place in the queue |
| Modify: higher quantity or any new price | Goes to the back of the queue at its price |
| Modify to a price that crosses | Trades as an incoming order first, the rest stays in the book |
| Quantity in a modify | The new open quantity; earlier fills are not subtracted |
| Market order, not enough liquidity | Fills what it can, the rest is cancelled. An empty book is not an error |
| Id of a resting order used again | Rejected with `DuplicateOrderId` |
| Id of a filled or cancelled order used again | Accepted: the book keeps no history |
| Quantity zero | Rejected with `ZeroQuantity`; to remove an order, cancel it |
| Total of a price level above `u64::MAX` | Rejected with `LevelQuantityOverflow` |
| Two orders of the same trader | They trade with each other: the book does not know who owns an order |

A rejected operation changes nothing. `tests/rules.rs` tests every row.

## How it works

```mermaid
flowchart LR
    caller[Caller] -->|limit, market, modify, cancel| rules[Matching rules]
    rules --> levels[Price levels<br/>BTreeMap per side]
    levels --> queues[FIFO queues<br/>linked list in a Vec]
    rules --> index[HashMap<br/>id to slot]
    index --> queues
    rules -->|fills, outcome or error| caller
```

- **One thread.** The result depends on the order of operations, so one book has one writer. Run one book
  per instrument to use more cores.
- **Integers.** `Ticks(i64)` and `Lots(u64)` compare exactly, and the compiler stops you from mixing them up.
- **No `unsafe`.** Queue links are indexes into a `Vec`, not pointers.

[ARCHITECTURE.md](ARCHITECTURE.md) explains the trade-offs.

## Correctness

`tests/model.rs` sends random operations to the book and to a reference model that is a plain list with no
levels or indexes. After every operation it compares the result or error, the fills in order and the whole
resting state, and checks that no volume is lost and that the book is not crossed. One test runs 512
sequences of up to 199 operations, which proptest shortens on failure. Another runs 200,000
operations on one book and prints its seed on failure; `ORDERBOOK_SEED=7 cargo test --test model` tries
another sequence.

## Performance

Nanoseconds per operation on an Apple M3 Pro with rustc 1.100.1, before → after the optimisation, from
`python3 scripts/compare.py --rounds 7` (median of 7 interleaved runs on a busy machine):

| Workload | mean | p50 | p99 |
|---|---:|---:|---:|
| 1,000 orders, spread out | 93.3 → 86.2 | 91.8 → 84.6 | 132.2 → 123.0 |
| 10,000 orders, spread out | 108.5 → 87.7 | 102.9 → 85.3 | 210.3 → 127.0 |
| 10,000 orders, crowded at the touch | 154.6 → 69.3 | 149.8 → 66.4 | 245.4 → 119.8 |

The percentiles are of batches of 64 operations, because the clock is too coarse to time one. The profile
showed that cancels spent their time searching the queue of a price level. Queues are now linked lists, so
there is nothing to search. The price is that a market order that sweeps many resting orders became 12% slower.

[docs/performance.md](docs/performance.md) has the full tables with the spread of the runs, the flamegraphs,
the method and its limits.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo bench --bench book            # Criterion
cargo bench --bench latency         # p50 and p99
cargo bench --bench profile -- medium target/flamegraph.svg   # macOS only
python3 scripts/compare.py          # before and after the optimisation; needs the full git history
```

## Limitations

- Only good-till-cancelled limit orders and market orders: no IOC, FOK, post-only, iceberg or stop orders.
- No self-trade prevention.
- The benchmark workload is synthetic and not calibrated to real market data.
- Memory stays at the size of the largest book seen; it is not given back.

Not financial advice. This is a software example, not a trading system.

## License

MIT
