//! Storage: price levels, FIFO queues and the id index. Trading rules live in `matching`.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::order::{Lots, Order, OrderId, Side, Ticks};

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

/// Orders at one price, oldest first.
#[derive(Debug, Clone, Default)]
struct Level {
    total: Lots,
    queue: VecDeque<Order>,
}

impl Level {
    fn view(&self, price: Ticks) -> LevelView {
        LevelView {
            price,
            qty: self.total,
            orders: self.queue.len(),
        }
    }
}

type Levels = BTreeMap<Ticks, Level>;

/// A limit order book for one instrument with price-time priority.
///
/// See the crate documentation for an example and `submit_limit`, `submit_market`, `modify` and
/// `cancel` for the rules.
#[derive(Debug, Clone, Default)]
pub struct OrderBook {
    bids: Levels,
    asks: Levels,
    /// Where each resting order is.
    index: HashMap<OrderId, (Side, Ticks)>,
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
        let &(side, price) = self.index.get(&id)?;
        let level = self.levels(side).get(&price)?;
        level.queue.iter().find(|order| order.id == id).copied()
    }

    /// The best level of a side: the highest bid or the lowest ask.
    #[must_use]
    pub fn best(&self, side: Side) -> Option<LevelView> {
        let (&price, level) = match side {
            Side::Buy => self.bids.last_key_value(),
            Side::Sell => self.asks.first_key_value(),
        }?;
        Some(level.view(price))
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
            .map(|(&price, level)| level.view(price))
    }

    /// The orders at one price in time priority, oldest first.
    pub fn orders_at(&self, side: Side, price: Ticks) -> impl Iterator<Item = Order> + '_ {
        self.levels(side)
            .get(&price)
            .into_iter()
            .flat_map(|level| level.queue.iter().copied())
    }

    fn levels(&self, side: Side) -> &Levels {
        match side {
            Side::Buy => &self.bids,
            Side::Sell => &self.asks,
        }
    }

    fn levels_mut(&mut self, side: Side) -> &mut Levels {
        match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        }
    }

    pub(crate) fn contains(&self, id: OrderId) -> bool {
        self.index.contains_key(&id)
    }

    /// Total quantity at a price, zero if the level does not exist.
    pub(crate) fn level_total(&self, side: Side, price: Ticks) -> Lots {
        self.levels(side)
            .get(&price)
            .map_or(Lots::ZERO, |level| level.total)
    }

    /// Puts an order at the back of the queue at its price.
    ///
    /// The caller has checked that the id is free and that the level total does not overflow.
    pub(crate) fn push_back(&mut self, order: Order) {
        let level = self.levels_mut(order.side).entry(order.price).or_default();
        level.total = Lots(level.total.0 + order.qty.0);
        level.queue.push_back(order);
        self.index.insert(order.id, (order.side, order.price));
    }

    /// Removes an order, and its level if it was the last one there.
    pub(crate) fn remove(&mut self, id: OrderId) -> Option<Order> {
        let (side, price) = self.index.remove(&id)?;
        let levels = self.levels_mut(side);
        let level = levels.get_mut(&price)?;
        let position = level.queue.iter().position(|order| order.id == id)?;
        let order = level.queue.remove(position)?;
        level.total = level.total.minus_part(order.qty);
        if level.queue.is_empty() {
            levels.remove(&price);
        }
        Some(order)
    }

    /// Lowers the quantity of an order without moving it in its queue.
    pub(crate) fn reduce(&mut self, id: OrderId, qty: Lots) {
        let Some(&(side, price)) = self.index.get(&id) else {
            return;
        };
        let Some(level) = self.levels_mut(side).get_mut(&price) else {
            return;
        };
        if let Some(order) = level.queue.iter_mut().find(|order| order.id == id) {
            level.total = level.total.minus_part(order.qty.minus_part(qty));
            order.qty = qty;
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
        let level = best.get_mut();
        while !want.is_zero() {
            let Some(maker) = level.queue.front_mut() else {
                break;
            };
            let traded = want.min(maker.qty);
            on_trade(maker.id, traded);
            want = want.minus_part(traded);
            level.total = level.total.minus_part(traded);
            maker.qty = maker.qty.minus_part(traded);
            if maker.qty.is_zero() {
                self.index.remove(&maker.id);
                level.queue.pop_front();
            }
        }
        if level.queue.is_empty() {
            best.remove();
        }
        want
    }
}
