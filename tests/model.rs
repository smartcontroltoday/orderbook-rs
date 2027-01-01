//! Random operations on the book and on the naive reference model must be indistinguishable:
//! same results and errors, same fills in the same order, same resting state after every step.

mod common;

use std::env;

use common::ops::{IDS, Op, Pair};
use orderbook::Side;
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

fn side() -> impl Strategy<Value = Side> {
    prop_oneof![Just(Side::Buy), Just(Side::Sell)]
}

/// Mostly small, so that queues and partial fills build up; sometimes zero or near the maximum.
fn qty() -> impl Strategy<Value = u64> {
    prop_oneof![
        20 => 1..=10_u64,
        1 => Just(0),
        1 => u64::MAX - 20..=u64::MAX,
        1 => u64::MAX / 2 - 5..=u64::MAX / 2 + 5,
    ]
}

/// A handful of prices, so that levels are shared and orders cross; sometimes the extremes.
fn price() -> impl Strategy<Value = i64> {
    prop_oneof![30 => -4..=4_i64, 1 => Just(i64::MIN), 1 => Just(i64::MAX)]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0..IDS, side(), price(), qty()).prop_map(|(id, s, p, q)| Op::Limit(id, s, p, q)),
        1 => (0..IDS, side(), qty()).prop_map(|(id, s, q)| Op::Market(id, s, q)),
        3 => (0..IDS, price(), qty()).prop_map(|(id, p, q)| Op::Modify(id, p, q)),
        2 => (0..IDS).prop_map(Op::Cancel),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: Some(Box::new(FileFailurePersistence::WithSource("regressions"))),
        ..ProptestConfig::default()
    })]

    /// On failure proptest prints the shortest sequence it can find and saves its seed.
    #[test]
    fn short_random_sequences_match_the_reference(ops in prop::collection::vec(op(), 1..200)) {
        let mut pair = Pair::default();
        for (step, &op) in ops.iter().enumerate() {
            if let Err(difference) = pair.step(op) {
                return Err(TestCaseError::fail(format!("step {step}, {op:?}: {difference}")));
            }
        }
    }
}

/// SplitMix64 (public domain, Sebastiano Vigna): the sequence of a seed never changes.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn op(&mut self) -> Op {
        let id = self.below(IDS);
        let side = if self.below(2) == 0 {
            Side::Buy
        } else {
            Side::Sell
        };
        let price = i64::try_from(self.below(9)).unwrap() - 4;
        let qty = match self.below(40) {
            0 => 0,
            1 => u64::MAX - self.below(20),
            _ => 1 + self.below(10),
        };
        match self.below(12) {
            0..=5 => Op::Limit(id, side, price, qty),
            6 => Op::Market(id, side, qty),
            7..=9 => Op::Modify(id, price, qty),
            _ => Op::Cancel(id),
        }
    }
}

/// One long life of a single book, which short sequences cannot show (reuse of freed storage,
/// for example). `ORDERBOOK_SEED=<n>` replays a failure or tries another sequence.
#[test]
fn long_random_sequence_matches_the_reference() {
    let seed = env::var("ORDERBOOK_SEED").map_or(1, |seed| seed.parse().unwrap());
    let mut random = Random(seed);
    let mut pair = Pair::default();
    for step in 0..200_000 {
        let op = random.op();
        if let Err(difference) = pair.step(op) {
            panic!("ORDERBOOK_SEED={seed}, step {step}, {op:?}: {difference}");
        }
    }

    println!("{:?}", pair.coverage);
    let seen = pair.coverage;
    for (what, count) in [
        ("fills", seen.fills),
        ("multi-level sweeps", seen.multi_level_sweeps),
        ("modifies that kept priority", seen.modifies_kept_priority),
        ("modifies that lost priority", seen.modifies_lost_priority),
        ("modifies that crossed", seen.modifies_crossed),
        (
            "market orders short of liquidity",
            seen.markets_short_of_liquidity,
        ),
        ("zero quantities", seen.zero_quantity),
        ("duplicate ids", seen.duplicate_id),
        ("unknown ids", seen.unknown_id),
        ("overflows", seen.overflow),
    ] {
        assert!(count >= 100, "only {count} {what}: the test lost its point");
    }
}
