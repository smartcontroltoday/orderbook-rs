//! Latency percentiles of the mixed workload.
//!
//! The clock is too coarse for one operation (see the "timer" line in the output), so there are
//! two measurements:
//!
//! * `batch`: 64 consecutive operations are timed together and divided by 64. Precise, but each
//!   sample is a mean, so one slow operation is diluted: the p99 is that of batches.
//! * `single`: every operation is timed alone. Values are whole clock steps and include the cost
//!   of reading the clock. Only useful for the tail, where an operation takes many steps.
//!
//! `--smoke` runs a tiny version for CI; `--csv` prints one line per scenario for scripts.

mod common;

use std::env;
use std::hint::black_box;
use std::time::Instant;

use common::{SCENARIOS, Workload, apply, fingerprint, warmed_book, workload};

const BATCH: usize = 64;

fn main() {
    let smoke = env::args().any(|arg| arg == "--smoke");
    let csv = env::args().any(|arg| arg == "--csv");
    let (operations, passes) = if smoke { (6_400, 1) } else { (640_000, 5) };

    let (step, cost) = timer();
    if csv {
        println!("scenario,mean,batch_p50,batch_p99,single_p50,single_p99,single_p999,fingerprint");
    } else {
        println!("timer: smallest step {step:.1} ns, one reading costs {cost:.1} ns");
        println!("{operations} operations x {passes} passes, batches of {BATCH}, ns per operation");
    }

    for scenario in SCENARIOS {
        let workload = workload(scenario, operations);
        let (fills, checksum) = fingerprint(&workload);
        let mut batch = Vec::new();
        let mut single = Vec::new();
        for _ in 0..passes {
            batch.extend(time(&workload, BATCH));
            single.extend(time(&workload, 1));
        }
        let mean = batch.iter().sum::<f64>() / batch.len() as f64;
        batch.sort_unstable_by(f64::total_cmp);
        single.sort_unstable_by(f64::total_cmp);
        let of = percentile;
        if csv {
            println!(
                "{},{mean:.2},{:.2},{:.2},{:.1},{:.1},{:.1},{checksum:016x}",
                scenario.name,
                of(&batch, 0.5),
                of(&batch, 0.99),
                of(&single, 0.5),
                of(&single, 0.99),
                of(&single, 0.999),
            );
            continue;
        }
        println!(
            "\n{}: {} resting orders, mean distance {} ticks, {fills} fills, checksum {checksum:016x}",
            scenario.name, scenario.resting, scenario.mean_distance
        );
        for (name, samples) in [("batch", &batch), ("single", &single)] {
            println!(
                "  {name:<6} p50 {:>8.1}  p90 {:>8.1}  p99 {:>8.1}  p99.9 {:>8.1}  max {:>10.1}",
                of(samples, 0.5),
                of(samples, 0.9),
                of(samples, 0.99),
                of(samples, 0.999),
                of(samples, 1.0),
            );
        }
        println!("  mean {mean:.1}");
        print_histogram(&single);
    }
}

/// Replays the measured part on a fresh warmed book; returns ns per operation of each batch.
fn time(workload: &Workload, batch: usize) -> Vec<f64> {
    let mut book = warmed_book(workload);
    let mut fills = Vec::with_capacity(1_024);
    let mut samples = Vec::with_capacity(workload.measured.len() / batch);
    for ops in workload.measured.chunks_exact(batch) {
        let start = Instant::now();
        for &op in ops {
            apply(&mut book, op, &mut fills);
            black_box(&fills);
        }
        samples.push(start.elapsed().as_nanos() as f64 / batch as f64);
    }
    samples
}

/// Nearest-rank percentile of sorted samples.
fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    let rank = (fraction * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// Share of single operations per power-of-two range of latency.
fn print_histogram(sorted: &[f64]) {
    let mut from = 0;
    let mut upper = 64.0;
    while from < sorted.len() {
        let to = sorted.partition_point(|&sample| sample < upper);
        let share = 100.0 * (to - from) as f64 / sorted.len() as f64;
        if to > from {
            let bar = "#".repeat((share / 2.0).ceil() as usize);
            println!("  single < {upper:>9} ns {share:>8.4}% {bar}");
        }
        from = to;
        upper *= 2.0;
    }
}

/// The smallest non-zero difference between two readings, and the mean cost of a reading, in ns.
fn timer() -> (f64, f64) {
    const READINGS: usize = 1_000_000;
    let start = Instant::now();
    let mut previous = start;
    let mut step = u128::MAX;
    for _ in 0..READINGS {
        let now = Instant::now();
        let elapsed = (now - previous).as_nanos();
        if elapsed > 0 {
            step = step.min(elapsed);
        }
        previous = now;
    }
    let cost = start.elapsed().as_nanos() as f64 / READINGS as f64;
    (step as f64, cost)
}
