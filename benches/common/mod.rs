//! The synthetic workload shared by all benchmarks.
//!
//! A workload is a fixed list of operations made from a fixed seed, so two versions of the book
//! replay exactly the same work. The mix is a plausible guess, not calibrated to market data.

// Each benchmark binary uses a different part of this module.
#![allow(dead_code)]

use std::collections::HashMap;

use orderbook::{Fill, Lots, OrderBook, OrderId, Side, Ticks};

/// Shape of the resting book.
#[derive(Debug, Clone, Copy)]
pub struct Scenario {
    pub name: &'static str,
    /// Number of resting orders the workload keeps the book at.
    pub resting: usize,
    /// Passive orders sit a geometrically distributed distance from the mid, with this mean.
    pub mean_distance: u64,
}

pub const SCENARIOS: [Scenario; 3] = [
    Scenario {
        name: "thin",
        resting: 1_000,
        mean_distance: 50,
    },
    Scenario {
        name: "medium",
        resting: 10_000,
        mean_distance: 50,
    },
    Scenario {
        name: "crowded",
        resting: 10_000,
        mean_distance: 5,
    },
];

pub const MEDIUM: Scenario = SCENARIOS[1];

#[derive(Debug, Clone, Copy)]
pub enum Op {
    Limit(OrderId, Side, Ticks, Lots),
    Market(OrderId, Side, Lots),
    Modify(OrderId, Ticks, Lots),
    Cancel(OrderId),
}

/// Operations that fill an empty book, then the ones to measure.
#[derive(Debug)]
pub struct Workload {
    pub warmup: Vec<Op>,
    pub measured: Vec<Op>,
}

/// SplitMix64 (public domain, Sebastiano Vigna).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn side(&mut self) -> Side {
        if self.below(2) == 0 {
            Side::Buy
        } else {
            Side::Sell
        }
    }

    fn passive_price(&mut self, side: Side, scenario: Scenario) -> Ticks {
        let mut distance = 1;
        while self.below(scenario.mean_distance) != 0 {
            distance += 1;
        }
        match side {
            Side::Buy => Ticks(MID - distance),
            Side::Sell => Ticks(MID + distance),
        }
    }
}

const MID: i64 = 100_000;

/// Generates operations while playing them on a book, to know which orders are still resting.
struct Generator {
    random: Random,
    scenario: Scenario,
    book: OrderBook,
    live: Vec<OrderId>,
    position: HashMap<OrderId, usize>,
    next_id: u64,
    ops: Vec<Op>,
}

impl Generator {
    fn id(&mut self) -> OrderId {
        self.next_id += 1;
        OrderId(self.next_id)
    }

    fn random_live(&mut self) -> OrderId {
        let bound = self.live.len() as u64;
        self.live[self.random.below(bound) as usize]
    }

    fn passive_limit(&mut self) -> Op {
        let side = self.random.side();
        let price = self.random.passive_price(side, self.scenario);
        let qty = Lots(1 + self.random.below(10));
        Op::Limit(self.id(), side, price, qty)
    }

    /// 4% market orders, 2% limit orders at the opposite best, 5% size reductions, 5% new prices,
    /// 84% passive orders and cancels, balanced to keep the book at its target size.
    fn mixed(&mut self) -> Op {
        let kind = self.random.below(100);
        let side = self.random.side();
        let qty = Lots(1 + self.random.below(20));
        match (kind, self.book.best(side.opposite())) {
            (0..=3, _) => Op::Market(self.id(), side, qty),
            (4..=5, Some(best)) => Op::Limit(self.id(), side, best.price, qty),
            (6..=15, _) => {
                let id = self.random_live();
                match self.book.order(id) {
                    Some(order) if kind <= 10 => {
                        Op::Modify(id, order.price, Lots(order.qty.0.div_ceil(2)))
                    }
                    Some(order) => {
                        let price = self.random.passive_price(order.side, self.scenario);
                        Op::Modify(id, price, order.qty)
                    }
                    None => unreachable!("{id} is tracked as live"),
                }
            }
            _ => {
                let adds_of_ten = if self.live.len() < self.scenario.resting {
                    6
                } else {
                    4
                };
                if self.random.below(10) < adds_of_ten {
                    self.passive_limit()
                } else {
                    Op::Cancel(self.random_live())
                }
            }
        }
    }

    fn play(&mut self, op: Op) {
        let mut fills = Vec::new();
        apply(&mut self.book, op, &mut fills);
        let touched = match op {
            Op::Limit(id, ..) | Op::Market(id, ..) | Op::Modify(id, ..) | Op::Cancel(id) => id,
        };
        for id in fills.iter().map(|fill| fill.maker).chain([touched]) {
            match (self.book.order(id).is_some(), self.position.get(&id)) {
                (true, None) => {
                    self.position.insert(id, self.live.len());
                    self.live.push(id);
                }
                (false, Some(&position)) => {
                    self.position.remove(&id);
                    self.live.swap_remove(position);
                    if let Some(&moved) = self.live.get(position) {
                        self.position.insert(moved, position);
                    }
                }
                _ => {}
            }
        }
        self.ops.push(op);
    }
}

/// Builds the workload of a scenario. The same arguments always give the same operations.
pub fn workload(scenario: Scenario, measured: usize) -> Workload {
    let mut generator = Generator {
        random: Random(10),
        scenario,
        book: OrderBook::new(),
        live: Vec::new(),
        position: HashMap::new(),
        next_id: 0,
        ops: Vec::new(),
    };
    while generator.live.len() < scenario.resting {
        let op = generator.passive_limit();
        generator.play(op);
    }
    // One full turnover, so that the measured part starts from a used book, not a fresh one.
    for _ in 0..4 * scenario.resting {
        let op = generator.mixed();
        generator.play(op);
    }
    let warmup = std::mem::take(&mut generator.ops);
    for _ in 0..measured {
        let op = generator.mixed();
        generator.play(op);
    }
    Workload {
        warmup,
        measured: generator.ops,
    }
}

/// Applies one operation. The workload contains only valid ones.
#[inline]
pub fn apply(book: &mut OrderBook, op: Op, fills: &mut Vec<Fill>) {
    fills.clear();
    let accepted = match op {
        Op::Limit(id, side, price, qty) => book.submit_limit(id, side, price, qty, fills).is_ok(),
        Op::Market(id, side, qty) => book.submit_market(id, side, qty, fills).is_ok(),
        Op::Modify(id, price, qty) => book.modify(id, price, qty, fills).is_ok(),
        Op::Cancel(id) => book.cancel(id).is_ok(),
    };
    assert!(accepted, "the workload contains an invalid {op:?}");
}

/// A book with the warm-up operations applied.
pub fn warmed_book(workload: &Workload) -> OrderBook {
    let mut book = OrderBook::new();
    let mut fills = Vec::new();
    for &op in &workload.warmup {
        apply(&mut book, op, &mut fills);
    }
    book
}

/// Number of fills and a checksum (FNV-1a) of all fills and of the final book. Two versions that
/// print the same value did the same work.
pub fn fingerprint(workload: &Workload) -> (u64, u64) {
    let mut book = warmed_book(workload);
    let mut fills = Vec::new();
    let mut count = 0;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |value: u64| {
        for byte in value.to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for &op in &workload.measured {
        apply(&mut book, op, &mut fills);
        count += fills.len() as u64;
        for fill in &fills {
            add(fill.maker.0);
            add(fill.taker.0);
            add(fill.price.0.cast_unsigned());
            add(fill.qty.0);
        }
    }
    for side in [Side::Buy, Side::Sell] {
        for level in book.depth(side) {
            for order in book.orders_at(side, level.price) {
                add(order.id.0);
                add(order.qty.0);
            }
        }
    }
    (count, hash)
}
