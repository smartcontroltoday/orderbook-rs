//! Storage: price levels and the id index. Trading rules live in `matching`.

use std::collections::{BTreeMap, HashMap};

use crate::order::{Lots, Order, OrderId, Side, Ticks};
use crate::queue::{Arena, Queue, Slot};

/// Summary of one price level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelView {
    /// Price of the level.
    pub price: Ticks,
    /// Sum of the open quantities of its orders.
    pub qty: Lots,
    /// Number of orders; never zero.
    pub orders: usize,
}

fn view(price: Ticks, queue: &Queue) -> LevelView {
    LevelView {
        price,
        qty: queue.total,
        orders: queue.len,
    }
}

type Levels = BTreeMap<Ticks, Queue>;

/// Borrows the levels of one side and leaves the other fields of the book free to use.
fn levels_mut<'a>(bids: &'a mut Levels, asks: &'a mut Levels, side: Side) -> &'a mut Levels {
    match side {
        Side::Buy => bids,
        Side::Sell => asks,
    }
}

/// A limit order book for one instrument with price-time priority.
///
/// See the crate documentation for an example and `submit_limit`, `submit_market`, `modify` and
/// `cancel` for the rules.
#[derive(Debug, Clone, Default)]
pub struct OrderBook {
    bids: Levels,
    asks: Levels,
    /// All resting orders, linked into the queues of their levels.
    arena: Arena,
    /// Where each resting order is in the arena.
    index: HashMap<OrderId, Slot>,
}

impl OrderBook {
    /// An empty book.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of resting orders.
    #[must_use]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    /// True if no order is resting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// The resting order with this id.
    #[must_use]
    pub fn order(&self, id: OrderId) -> Option<Order> {
        self.index.get(&id).map(|&slot| *self.arena.order(slot))
    }

    /// The best level of a side: the highest bid or the lowest ask.
    #[must_use]
    pub fn best(&self, side: Side) -> Option<LevelView> {
        let (&price, queue) = match side {
            Side::Buy => self.bids.last_key_value(),
            Side::Sell => self.asks.first_key_value(),
        }?;
        Some(view(price, queue))
    }

    /// All levels of a side, best first.
    pub fn depth(&self, side: Side) -> impl Iterator<Item = LevelView> + '_ {
        let (bids, asks) = match side {
            Side::Buy => (Some(self.bids.iter().rev()), None),
            Side::Sell => (None, Some(self.asks.iter())),
        };
        bids.into_iter()
            .flatten()
            .chain(asks.into_iter().flatten())
            .map(|(&price, queue)| view(price, queue))
    }

    /// The orders at one price in time priority, oldest first.
    pub fn orders_at(&self, side: Side, price: Ticks) -> impl Iterator<Item = Order> + '_ {
        self.levels(side)
            .get(&price)
            .into_iter()
            .flat_map(|queue| self.arena.iter(queue))
    }

    fn levels(&self, side: Side) -> &Levels {
        match side {
            Side::Buy => &self.bids,
            Side::Sell => &self.asks,
        }
    }

    pub(crate) fn contains(&self, id: OrderId) -> bool {
        self.index.contains_key(&id)
    }

    /// Total quantity at a price, zero if the level does not exist.
    pub(crate) fn level_total(&self, side: Side, price: Ticks) -> Lots {
        self.levels(side)
            .get(&price)
            .map_or(Lots::ZERO, |queue| queue.total)
    }

    /// Puts an order at the back of the queue at its price.
    ///
    /// The caller has checked that the id is free and that the level total does not overflow.
    pub(crate) fn push_back(&mut self, order: Order) {
        let levels = levels_mut(&mut self.bids, &mut self.asks, order.side);
        let queue = levels.entry(order.price).or_default();
        let slot = self.arena.push_back(queue, order);
        self.index.insert(order.id, slot);
    }

    /// Removes an order, and its level if it was the last one there.
    pub(crate) fn remove(&mut self, id: OrderId) -> Option<Order> {
        let slot = self.index.remove(&id)?;
        let &Order { side, price, .. } = self.arena.order(slot);
        let levels = levels_mut(&mut self.bids, &mut self.asks, side);
        let queue = levels.get_mut(&price)?;
        let order = self.arena.unlink(queue, slot);
        if queue.len == 0 {
            levels.remove(&price);
        }
        Some(order)
    }

    /// Lowers the quantity of an order without moving it in its queue.
    pub(crate) fn reduce(&mut self, id: OrderId, qty: Lots) {
        let Some(&slot) = self.index.get(&id) else {
            return;
        };
        let &Order {
            side,
            price,
            qty: old,
            ..
        } = self.arena.order(slot);
        let levels = levels_mut(&mut self.bids, &mut self.asks, side);
        if let Some(queue) = levels.get_mut(&price) {
            self.arena.reduce(queue, slot, old.minus_part(qty));
        }
    }

    /// Trades up to `want` lots against the best level of `side`, oldest order first, and returns
    /// what is still wanted. Calls `on_trade` with each maker id and traded quantity.
    pub(crate) fn take_from_best(
        &mut self,
        side: Side,
        mut want: Lots,
        mut on_trade: impl FnMut(OrderId, Lots),
    ) -> Lots {
        let best = match side {
            Side::Buy => self.bids.last_entry(),
            Side::Sell => self.asks.first_entry(),
        };
        let Some(mut best) = best else {
            return want;
        };
        let queue = best.get_mut();
        while !want.is_zero() {
            let Some(slot) = queue.front() else {
                break;
            };
            let &Order { id, qty, .. } = self.arena.order(slot);
            let traded = want.min(qty);
            on_trade(id, traded);
            want = want.minus_part(traded);
            if traded == qty {
                self.index.remove(&id);
                self.arena.unlink(queue, slot);
            } else {
                self.arena.reduce(queue, slot, traded);
            }
        }
        if queue.len == 0 {
            best.remove();
        }
        want
    }
}
