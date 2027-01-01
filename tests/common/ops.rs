//! Operations as data, and the step that applies one to both books and compares everything.

use orderbook::{
    Fill, LevelView, Lots, Order, OrderBook, OrderError, OrderId, Outcome, Side, Ticks,
};

use super::reference::Reference;

/// Ids are drawn from `0..IDS`, so duplicates and reuse are common.
pub const IDS: u64 = 24;

#[derive(Debug, Clone, Copy)]
pub enum Op {
    Limit(u64, Side, i64, u64),
    Market(u64, Side, u64),
    Modify(u64, i64, u64),
    Cancel(u64),
}

/// How often each interesting situation occurred, so that a test can show it was exercised.
#[derive(Debug, Default, Clone, Copy)]
pub struct Coverage {
    pub fills: u64,
    pub multi_level_sweeps: u64,
    pub modifies_kept_priority: u64,
    pub modifies_lost_priority: u64,
    pub modifies_crossed: u64,
    pub markets_short_of_liquidity: u64,
    pub zero_quantity: u64,
    pub duplicate_id: u64,
    pub unknown_id: u64,
    pub overflow: u64,
}

/// The real book and the reference model, driven together.
#[derive(Debug, Default)]
pub struct Pair {
    pub book: OrderBook,
    pub reference: Reference,
    pub coverage: Coverage,
}

/// What one operation returned: the cancelled order or the outcome, plus the fills.
type Returned = (Result<(Outcome, Option<Order>), OrderError>, Vec<Fill>);

impl Pair {
    /// Applies `op` to both books and checks every observable result and invariant.
    pub fn step(&mut self, op: Op) -> Result<(), String> {
        let before = self.reference.clone();
        let real = self.apply_to_book(op);
        let model = self.apply_to_reference(op);
        if real != model {
            return Err(format!("returned {real:?}, reference {model:?}"));
        }
        self.compare_resting_state()?;
        self.check_not_crossed()?;
        check_conservation(op, &before, &self.book, &real)?;
        self.count(op, &before, &real);
        Ok(())
    }

    fn apply_to_book(&mut self, op: Op) -> Returned {
        let mut fills = Vec::new();
        let book = &mut self.book;
        let result = match op {
            Op::Limit(id, side, price, qty) => book
                .submit_limit(OrderId(id), side, Ticks(price), Lots(qty), &mut fills)
                .map(|outcome| (outcome, None)),
            Op::Market(id, side, qty) => book
                .submit_market(OrderId(id), side, Lots(qty), &mut fills)
                .map(|outcome| (outcome, None)),
            Op::Modify(id, price, qty) => book
                .modify(OrderId(id), Ticks(price), Lots(qty), &mut fills)
                .map(|outcome| (outcome, None)),
            Op::Cancel(id) => book
                .cancel(OrderId(id))
                .map(|order| (Outcome::default(), Some(order))),
        };
        (result, fills)
    }

    fn apply_to_reference(&mut self, op: Op) -> Returned {
        let model = &mut self.reference;
        let result = match op {
            Op::Limit(id, side, price, qty) => {
                model.limit(OrderId(id), side, Ticks(price), Lots(qty))
            }
            Op::Market(id, side, qty) => model.market(OrderId(id), side, Lots(qty)),
            Op::Modify(id, price, qty) => model.modify(OrderId(id), Ticks(price), Lots(qty)),
            Op::Cancel(id) => {
                let cancelled = model.cancel(OrderId(id));
                return (
                    cancelled.map(|order| (Outcome::default(), Some(order))),
                    Vec::new(),
                );
            }
        };
        match result {
            Ok((outcome, fills)) => (Ok((outcome, None)), fills),
            Err(error) => (Err(error), Vec::new()),
        }
    }

    /// Every public query of the book against the flat list of the reference.
    fn compare_resting_state(&self) -> Result<(), String> {
        let (book, model) = (&self.book, &self.reference);
        if book.len() != model.orders.len() || book.is_empty() != model.orders.is_empty() {
            return Err(format!("len {}, reference {model:?}", book.len()));
        }
        for side in [Side::Buy, Side::Sell] {
            let mut prices: Vec<Ticks> = model
                .orders
                .iter()
                .filter(|order| order.side == side)
                .map(|order| order.price)
                .collect();
            prices.sort_unstable();
            prices.dedup();
            if side == Side::Buy {
                prices.reverse();
            }
            let mut expected_depth = Vec::new();
            for &price in &prices {
                let expected: Vec<Order> = model
                    .orders
                    .iter()
                    .filter(|order| order.side == side && order.price == price)
                    .copied()
                    .collect();
                let queue: Vec<Order> = book.orders_at(side, price).collect();
                if queue != expected {
                    return Err(format!("queue {queue:?}, reference {expected:?}"));
                }
                let total = model.total_at(side, price);
                expected_depth.push(LevelView {
                    price,
                    qty: Lots(u64::try_from(total).map_err(|error| error.to_string())?),
                    orders: expected.len(),
                });
            }
            let depth: Vec<LevelView> = book.depth(side).collect();
            if depth != expected_depth {
                return Err(format!("depth {depth:?}, reference {expected_depth:?}"));
            }
            if book.best(side) != expected_depth.first().copied() {
                return Err(format!("best {side:?} is {:?}", book.best(side)));
            }
        }
        for id in (0..IDS).map(OrderId) {
            let expected = model.orders.iter().find(|order| order.id == id).copied();
            if book.order(id) != expected {
                return Err(format!(
                    "order {:?}, reference {expected:?}",
                    book.order(id)
                ));
            }
        }
        Ok(())
    }

    fn check_not_crossed(&self) -> Result<(), String> {
        match (self.book.best(Side::Buy), self.book.best(Side::Sell)) {
            (Some(bid), Some(ask)) if bid.price >= ask.price => {
                Err(format!("crossed: bid {bid:?}, ask {ask:?}"))
            }
            _ => Ok(()),
        }
    }

    fn count(&mut self, op: Op, before: &Reference, (result, fills): &Returned) {
        let seen = &mut self.coverage;
        seen.fills += fills.len() as u64;
        seen.multi_level_sweeps +=
            u64::from(fills.first().map(|fill| fill.price) != fills.last().map(|fill| fill.price));
        match (op, result) {
            (_, Err(OrderError::ZeroQuantity)) => seen.zero_quantity += 1,
            (_, Err(OrderError::DuplicateOrderId(_))) => seen.duplicate_id += 1,
            (_, Err(OrderError::UnknownOrder(_))) => seen.unknown_id += 1,
            (_, Err(OrderError::LevelQuantityOverflow(_))) => seen.overflow += 1,
            (Op::Market(..), Ok((outcome, _))) => {
                seen.markets_short_of_liquidity += u64::from(outcome.cancelled.0 > 0);
            }
            (Op::Modify(id, price, qty), Ok(_)) => {
                let kept = before
                    .orders
                    .iter()
                    .any(|order| order.id.0 == id && order.price.0 == price && qty <= order.qty.0);
                seen.modifies_kept_priority += u64::from(kept);
                seen.modifies_lost_priority += u64::from(!kept);
                seen.modifies_crossed += u64::from(!fills.is_empty());
            }
            _ => {}
        }
    }
}

/// Resting volume before + volume brought in = resting after + 2 x traded + cancelled. Each trade
/// takes its quantity from a maker and from the taker, hence twice.
///
/// The totals come from the public queries of the real book, not from the reference.
fn check_conservation(
    op: Op,
    before: &Reference,
    book: &OrderBook,
    (result, fills): &Returned,
) -> Result<(), String> {
    let resting_before: u128 = before.orders.iter().map(|o| u128::from(o.qty.0)).sum();
    let resting_after: u128 = [Side::Buy, Side::Sell]
        .into_iter()
        .flat_map(|side| book.depth(side))
        .map(|level| u128::from(level.qty.0))
        .sum();
    let traded: u128 = fills.iter().map(|fill| u128::from(fill.qty.0)).sum();
    let Ok((outcome, cancelled_order)) = result else {
        return if resting_before == resting_after && fills.is_empty() {
            Ok(())
        } else {
            Err("a rejected operation changed the book".to_string())
        };
    };
    let (brought_in, dropped) = match op {
        Op::Limit(_, _, _, qty) | Op::Market(_, _, qty) => (qty, outcome.cancelled.0),
        Op::Modify(id, _, qty) => {
            let old = before.orders.iter().find(|order| order.id.0 == id);
            (qty, old.map_or(0, |order| order.qty.0))
        }
        Op::Cancel(_) => (0, cancelled_order.map_or(0, |order| order.qty.0)),
    };
    let parts = u128::from(outcome.filled.0)
        + u128::from(outcome.resting.0)
        + u128::from(outcome.cancelled.0);
    if parts != u128::from(brought_in) || traded != u128::from(outcome.filled.0) {
        return Err(format!("{outcome:?} does not add up to {brought_in}"));
    }
    if resting_before + u128::from(brought_in) != resting_after + 2 * traded + u128::from(dropped) {
        return Err(format!("volume lost: {resting_before} -> {resting_after}"));
    }
    Ok(())
}
