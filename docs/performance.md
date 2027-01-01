# Performance

## Baseline: `BTreeMap` levels with `VecDeque` queues

Apple M3 Pro (11 cores), 18 GB, macOS 26.4.1, rustc 1.100.1, default `bench` profile. Other programs
were running (load average 6 to 9 during the run), and the laptop was on battery power.

`cargo bench --bench latency`, nanoseconds per operation, batches of 64 operations:

| Scenario | mean | p50 | p99 |
|---|---:|---:|---:|
| thin | 107.0 | 99.0 | 329.4 |
| medium | 115.5 | 108.1 | 292.3 |
| crowded | 185.8 | 161.5 | 584.6 |

`cargo bench --bench book`, median for the whole iteration:

| Benchmark | operations | time |
|---|---:|---:|
| mixed/thin | 10,000 | 807.74 µs |
| mixed/medium | 10,000 | 824.21 µs |
| mixed/crowded | 10,000 | 1.3342 ms |
| cancel | 1,000 | 61.259 µs |
| add | 1,000 | 39.018 µs |
| market_100_lots | 100 | 28.324 µs |

An earlier run of the same code was 14 to 31% slower, so a single run cannot prove a small gain.
