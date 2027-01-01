# Performance

One optimisation was made, chosen from a profile. It removed the scan of a price level's queue from cancel
and modify. On the mixed workload the mean cost per operation fell by 8% to 55%, depending on how many
orders share a level. Large market orders became 12% slower.

## Setup

| | |
|---|---|
| Hardware | Apple M3 Pro, 11 cores, 18 GB, on battery power |
| System | macOS 26.4.1 |
| Compiler | rustc 1.100.1 (20ddd0171 2026-11-25), `cargo bench` profile, no extra flags |
| Load | Other programs were compiling and running: 1-minute load average 4.8 to 12.8 |
| Before | The last commit without `src/queue.rs`: `BTreeMap` levels, a `VecDeque` of orders in each |
| After | `BTreeMap` levels, queues linked inside one `Vec`, the index stores the slot |

## Workload

`benches/common/mod.rs` generates a fixed list of operations from a fixed seed: 84% passive orders and
cancels, balanced to hold the book at its target size, 10% modifies (half reduce the size, half
change the price), 4% market orders, 2% limit orders at the opposite best price. Passive prices follow a
geometric distribution around a fixed mid. Cancels pick any resting order with equal probability. Each run
first fills the book and turns it over; that part is not measured.

| Scenario | Resting orders | Mean distance from the mid |
|---|---:|---:|
| thin | 1,000 | 50 ticks |
| medium | 10,000 | 50 ticks |
| crowded | 10,000 | 5 ticks |

The mix is a guess, not calibrated to an exchange feed. The scenarios were fixed before profiling.

## The profile before

`cargo bench --bench profile -- <scenario> <file.svg>` on the earlier version, self time by function (the
flamegraph is from another run, so its shares differ by a point or so):

| Function | thin | medium | crowded |
|---|---:|---:|---:|
| `OrderBook::remove` | 26.0% | 30.5% | 48.7% |
| `OrderBook::order` | 7.0% | 8.9% | 12.5% |
| `HashMap` insert, contains, remove | 25.3% | 23.5% | 16.8% |

![Flamegraph before, medium scenario](flamegraph-before.svg)

`remove` and `order` are the two functions that search a `VecDeque` for an id, and their share grows with the
length of the queues. Both also look up the level in the `BTreeMap`, and a function-level profile does not
separate the two. But the crowded book has fewer levels, so the tree lookup gets cheaper there while the share
of these functions rises. That points to the scan.

## The change

The orders of all levels now live in one `Vec`, and each queue is a doubly linked list of indexes into it.
The id index stores the slot, so a cancel unlinks the order directly. Nothing else was optimised: same
`BTreeMap`, same hasher, same `matching.rs`.

![Flamegraph after, medium scenario](flamegraph-after.svg)

In the second flamegraph the hash map functions no longer appear on their own. The compiler now inlines them
into their callers, so their time is inside `remove`, `submit_limit` and `match_and_rest`. The shares of the
two graphs are therefore not comparable function by function.

## Before and after

`python3 scripts/compare.py --rounds 7`. Both versions use the same harness and replay the same operations,
and the script checks that they produce the same fills and the same final book. Runs alternate between the
versions. All values are nanoseconds per operation: the median of 7 runs, with the lowest and highest in
brackets.

Latency run (`benches/latency.rs`; `mean` and `batch` come from batches of 64 operations, `single` from
operations timed one by one):

| Workload | Metric | Before | After | Change |
|---|---|---:|---:|---:|
| thin | mean | 93.3 (92.5 to 108.5) | 86.2 (83.9 to 95.8) | -8% |
| thin | batch_p50 | 91.8 (91.2 to 100.2) | 84.6 (82.7 to 87.9) | -8% |
| thin | batch_p99 | 132.2 (128.9 to 326.8) | 123.0 (117.8 to 286.4) | -7% |
| thin | single_p50 | 83.0 (83.0 to 83.0) | 83.0 (83.0 to 83.0) | +0% |
| thin | single_p99 | 250.0 (250.0 to 333.0) | 208.0 (208.0 to 250.0) | -17% |
| thin | single_p999 | 334.0 (333.0 to 750.0) | 292.0 (250.0 to 458.0) | -13% |
| medium | mean | 108.5 (101.2 to 194.9) | 87.7 (85.0 to 95.5) | -19% |
| medium | batch_p50 | 102.9 (99.6 to 117.2) | 85.3 (84.0 to 89.2) | -17% |
| medium | batch_p99 | 210.3 (141.3 to 684.9) | 127.0 (117.8 to 242.8) | -40% |
| medium | single_p50 | 83.0 (83.0 to 84.0) | 83.0 (83.0 to 83.0) | +0% |
| medium | single_p99 | 292.0 (250.0 to 542.0) | 209.0 (208.0 to 291.0) | -28% |
| medium | single_p999 | 459.0 (334.0 to 1291.0) | 292.0 (250.0 to 708.0) | -36% |
| crowded | mean | 154.6 (150.1 to 356.5) | 69.3 (65.9 to 84.8) | -55% |
| crowded | batch_p50 | 149.8 (147.8 to 184.9) | 66.4 (64.5 to 72.3) | -56% |
| crowded | batch_p99 | 245.4 (212.9 to 2297.5) | 119.8 (92.5 to 189.4) | -51% |
| crowded | single_p50 | 83.0 (83.0 to 125.0) | 42.0 (42.0 to 42.0) | -49% |
| crowded | single_p99 | 625.0 (584.0 to 1125.0) | 167.0 (167.0 to 291.0) | -73% |
| crowded | single_p999 | 916.0 (791.0 to 2625.0) | 250.0 (209.0 to 459.0) | -73% |

Criterion (`benches/book.rs`; each iteration starts from a clone of the same book):

| Workload | Metric | Before | After | Change |
|---|---|---:|---:|---:|
| add | median | 36.9 (36.7 to 39.3) | 36.2 (30.0 to 52.9) | -2% |
| cancel | median | 62.1 (59.6 to 65.2) | 36.0 (35.7 to 36.5) | -42% |
| market_100_lots | median | 261.6 (260.2 to 272.5) | 292.7 (289.3 to 657.4) | +12% |
| mixed/crowded | median | 133.5 (130.2 to 140.4) | 36.4 (34.8 to 38.0) | -73% |
| mixed/medium | median | 78.6 (76.5 to 83.5) | 57.5 (56.3 to 76.7) | -27% |
| mixed/thin | median | 73.2 (71.5 to 100.0) | 64.4 (60.2 to 70.9) | -12% |

- **Better:** cancels, and every mixed workload. The gain grows with the number of orders per level.
- **Worse:** `market_100_lots`, where each order sweeps many resting orders of 1 to 10 lots. The likely
  reason is that a linked list jumps around in memory while a `VecDeque` is read in sequence; this was not
  profiled separately. The workload has far more cancels
  than sweeps, so the trade is worth it here. For a flow of mostly large sweeps it would not be.
- **Unchanged within the noise:** adding an order.
- **Uncertain:** the thin and medium `batch_p99`. Their ranges before and after overlap widely.

## Clock resolution

On this machine `Instant` advances in steps of about 41.67 ns (the latency run printed a smallest step of 41.0 ns,
because it counts whole nanoseconds) and one reading cost 24.6 ns. One operation takes one or two steps, so it
cannot be resolved alone. Hence two measurements:

- **Batches of 64** are precise, but each sample is a mean. Their p99 is the p99 of batches, which hides a
  single slow operation among 63 fast ones.
- **Single operations** show the tail, in whole clock steps and with the cost of the clock included. The
  p50 of 83 ns means two steps, no more.

## What the numbers do not show

- **Latency of a trading system.** No network, parsing, risk checks or hand-over between threads is included.
- **Cold starts.** Operations are replayed back to back, so caches and branch predictors are warm. The same
  operation after a pause would be slower.
- **Queueing.** The next operation starts when the previous one ends. Bursts that arrive faster than the book
  works are not modelled.
- **A quiet machine.** The highest values come from other programs as much as from the book. Treat p99 and
  above as upper bounds for this machine, and compare only the two columns.
- **Other hardware.** Nothing was measured on x86 or on a server.

Latency run and Criterion differ for the same workload because Criterion starts from a fresh copy of the book
and replays only 10,000 operations.

## Reproduce

```sh
python3 scripts/compare.py --rounds 7                              # about 17 minutes
cargo bench --bench latency                                        # the current version only
cargo bench --bench profile -- medium target/flamegraph.svg        # macOS only
```

For the profile before the change, run the last command in a checkout of the earlier version:
`git log --diff-filter=A --format=%H -- src/queue.rs` prints the commit that made the change, and its
parent already contains the benchmarks.

`compare.py` finds the earlier version in the git history and builds it with the current `benches/`, so only
`src/` differs. CI runs the benchmarks once to check that they work and applies no time limits.
