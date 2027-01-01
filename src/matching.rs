//! The trading rules: validation, price-time matching, and when a modify keeps priority.

use crate::book::OrderBook;
use crate::order::{Fill, Lots, Order, OrderError, OrderId, Outcome, Side, Ticks};

impl OrderBook {
    /// Submits a limit order. It trades against the opposite side while prices cross, at the
    /// makers' prices, and the rest joins the back of the queue at `price`.
    ///
    /// Fills are appended to `fills` in execution order; the buffer is not cleared, so a caller
    /// can reuse one allocation.
    ///
    /// # Errors
    /// Checked in this order, before anything changes: [`OrderError::ZeroQuantity`],
    /// [`OrderError::DuplicateOrderId`], [`OrderError::LevelQuantityOverflow`].
    pub fn submit_limit(
        &mut self,
        id: OrderId,
        side: Side,
        price: Ticks,
        qty: Lots,
        fills: &mut Vec<Fill>,
    ) -> Result<Outcome, OrderError> {
        self.check_new(id, qty)?;
        self.check_level_total(side, price, Lots::ZERO, qty)?;
        let order = Order {
            id,
            side,
            price,
            qty,
        };
        Ok(self.match_and_rest(order, fills))
    }

    /// Submits a market order. It trades at any price until it is filled or the opposite side is
    /// empty; what is left is cancelled and never rests. An empty book is not an error: the
    /// outcome then has `filled` zero and everything in `cancelled`.
    ///
    /// # Errors
    /// [`OrderError::ZeroQuantity`], then [`OrderError::DuplicateOrderId`] if an order with this
    /// id is resting. Nothing changes in either case.
    pub fn submit_market(
        &mut self,
        id: OrderId,
        side: Side,
        qty: Lots,
        fills: &mut Vec<Fill>,
    ) -> Result<Outcome, OrderError> {
        self.check_new(id, qty)?;
        let left = self.match_incoming(id, side, None, qty, fills);
        Ok(Outcome {
            filled: qty.minus_part(left),
            resting: Lots::ZERO,
            cancelled: left,
        })
    }

    /// Cancels a resting order and returns it as it was, with its open quantity.
    ///
    /// # Errors
    /// [`OrderError::UnknownOrder`] if it is not resting (never seen, filled or cancelled).
    pub fn cancel(&mut self, id: OrderId) -> Result<Order, OrderError> {
        self.remove(id).ok_or(OrderError::UnknownOrder(id))
    }

    /// Changes the price and the open quantity of a resting order. `qty` is the new *open*
    /// quantity, not the original total: earlier fills are not subtracted from it.
    ///
    /// Priority is kept only if the price is unchanged and the quantity is the same or lower.
    /// Any other change is a cancel and a new order with the same id: it goes to the back of the
    /// queue at its price, and if the new price crosses the book it trades as a taker first.
    ///
    /// # Errors
    /// Checked in this order: [`OrderError::ZeroQuantity`] (use `cancel`),
    /// [`OrderError::UnknownOrder`], [`OrderError::LevelQuantityOverflow`]. The order then stays
    /// as it was, with its priority.
    pub fn modify(
        &mut self,
        id: OrderId,
        price: Ticks,
        qty: Lots,
        fills: &mut Vec<Fill>,
    ) -> Result<Outcome, OrderError> {
        if qty.is_zero() {
            return Err(OrderError::ZeroQuantity);
        }
        let old = self.order(id).ok_or(OrderError::UnknownOrder(id))?;
        let same_price = price == old.price;
        if same_price && qty <= old.qty {
            self.reduce(id, qty);
            return Ok(Outcome {
                resting: qty,
                ..Outcome::default()
            });
        }
        let leaving = if same_price { old.qty } else { Lots::ZERO };
        self.check_level_total(old.side, price, leaving, qty)?;
        self.remove(id);
        Ok(self.match_and_rest(Order { price, qty, ..old }, fills))
    }

    fn check_new(&self, id: OrderId, qty: Lots) -> Result<(), OrderError> {
        if qty.is_zero() {
            Err(OrderError::ZeroQuantity)
        } else if self.contains(id) {
            Err(OrderError::DuplicateOrderId(id))
        } else {
            Ok(())
        }
    }

    /// Checks that `joining` lots fit into a level after `leaving` lots have left it.
    ///
    /// Using the full quantity is exact, not pessimistic, for an order that trades first: if it
    /// crosses, its own side has no level at its price, because the book was not crossed before.
    fn check_level_total(
        &self,
        side: Side,
        price: Ticks,
        leaving: Lots,
        joining: Lots,
    ) -> Result<(), OrderError> {
        self.level_total(side, price)
            .minus_part(leaving)
            .checked_add(joining)
            .map(|_| ())
            .ok_or(OrderError::LevelQuantityOverflow(price))
    }

    fn match_and_rest(&mut self, order: Order, fills: &mut Vec<Fill>) -> Outcome {
        let left = self.match_incoming(order.id, order.side, Some(order.price), order.qty, fills);
        if !left.is_zero() {
            self.push_back(Order { qty: left, ..order });
        }
        Outcome {
            filled: order.qty.minus_part(left),
            resting: left,
            cancelled: Lots::ZERO,
        }
    }

    /// Trades level by level, best price first, and returns the quantity that found no match.
    fn match_incoming(
        &mut self,
        taker: OrderId,
        taker_side: Side,
        limit: Option<Ticks>,
        qty: Lots,
        fills: &mut Vec<Fill>,
    ) -> Lots {
        let maker_side = taker_side.opposite();
        let mut left = qty;
        while !left.is_zero() {
            let Some(best) = self.best(maker_side) else {
                break;
            };
            let price = best.price;
            if limit.is_some_and(|limit| !taker_side.accepts(limit, price)) {
                break;
            }
            left = self.take_from_best(maker_side, left, |maker, qty| {
                fills.push(Fill {
                    maker,
                    taker,
                    taker_side,
                    price,
                    qty,
                });
            });
        }
        left
    }
}
