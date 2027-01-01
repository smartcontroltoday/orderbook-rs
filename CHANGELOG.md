# Changelog

## 0.1.0 (2027-01-01)

- Limit and market orders, cancel and modify with price-time priority, integer ticks and lots.
- Property tests against a naive reference model.
- Criterion benchmarks, a latency run with p50 and p99, a profiler that writes flamegraphs.
- Orders are linked in an arena instead of `VecDeque` queues: cancel and modify no longer scan.
