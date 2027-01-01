//! Criterion benchmarks. `mixed/*` replays the workload; the others isolate one operation on the
//! `medium` book. Every iteration starts from a clone of the same warmed book; cloning and
//! dropping are not timed. Throughput is in operations.

mod common;

use std::hint::black_box;

use common::{MEDIUM, Op, Random, SCENARIOS, apply, warmed_book, workload};
use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use orderbook::{Lots, OrderBook, OrderId, Side, Ticks};

fn replay(criterion: &mut Criterion, name: &str, book: &OrderBook, ops: &[Op]) {
    let mut group = criterion.benchmark_group("book");
    group.throughput(Throughput::Elements(ops.len() as u64));
    group.bench_function(name, |bencher| {
        bencher.iter_batched_ref(
            || (book.clone(), Vec::with_capacity(1_024)),
            |(book, fills)| {
                for &op in ops {
                    apply(book, op, fills);
                    black_box(&*fills);
                }
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn mixed(criterion: &mut Criterion) {
    for scenario in SCENARIOS {
        let workload = workload(scenario, 10_000);
        let book = warmed_book(&workload);
        let name = format!("mixed/{}", scenario.name);
        replay(criterion, &name, &book, &workload.measured);
    }
}

fn single_operations(criterion: &mut Criterion) {
    let workload = workload(MEDIUM, 0);
    let book = warmed_book(&workload);
    let mut random = Random(11);

    let mut resting: Vec<OrderId> = [Side::Buy, Side::Sell]
        .into_iter()
        .flat_map(|side| book.depth(side).map(move |level| (side, level.price)))
        .flat_map(|(side, price)| book.orders_at(side, price).map(|order| order.id))
        .collect();
    for last in (1..resting.len()).rev() {
        resting.swap(last, random.below(last as u64 + 1) as usize);
    }
    let cancels: Vec<Op> = resting.into_iter().take(1_000).map(Op::Cancel).collect();
    replay(criterion, "cancel", &book, &cancels);

    let free_id = 1_000_000_000;
    let adds: Vec<Op> = (0..1_000)
        .map(|n| {
            let distance = 1 + random.below(MEDIUM.mean_distance).cast_signed();
            let id = OrderId(free_id + n);
            Op::Limit(id, Side::Buy, Ticks(99_900 - distance), Lots(5))
        })
        .collect();
    replay(criterion, "add", &book, &adds);

    let sweeps: Vec<Op> = (0..100)
        .map(|n| Op::Market(OrderId(free_id + n), Side::Buy, Lots(100)))
        .collect();
    replay(criterion, "market_100_lots", &book, &sweeps);
}

criterion_group!(benches, mixed, single_operations);
criterion_main!(benches);
