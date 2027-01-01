//! A deliberately naive order book to compare the real one with.
//!
//! All resting orders sit in one `Vec` in arrival order. There are no levels, totals or indexes:
//! every question is answered by scanning the whole list, so none of the bookkeeping that could
//! go wrong in the real book exists here. It shares only the public value types.

use orderbook::{Fill, Lots, Order, OrderError, OrderId, Outcome, Side, Ticks};

#[derive(Debug, Clone, Default)]
pub struct Reference {
    /// Position in the list is time priority.
    pub orders: Vec<Order>,
}

/// A successful operation as the book after it, its outcome and its fills.
type Step = (Reference, Outcome, Vec<Fill>);

impl Reference {
    pub fn limit(
        &mut self,
        id: OrderId,
        side: Side,
        price: Ticks,
        qty: Lots,
    ) -> Result<(Outcome, Vec<Fill>), OrderError> {
        self.reject_bad_input(id, qty)?;
        let step = self.after_limit(Order {
            id,
            side,
            price,
            qty,
        })?;
        Ok(self.apply(step))
    }

    pub fn market(
        &mut self,
        id: OrderId,
        side: Side,
        qty: Lots,
    ) -> Result<(Outcome, Vec<Fill>), OrderError> {
        self.reject_bad_input(id, qty)?;
        let (left, fills) = self.trade(id, side, None, qty.0);
        let outcome = Outcome {
            filled: Lots(qty.0 - left),
            resting: Lots(0),
            cancelled: Lots(left),
        };
        Ok((outcome, fills))
    }

    pub fn cancel(&mut self, id: OrderId) -> Result<Order, OrderError> {
        let position = self.find(id)?;
        Ok(self.orders.remove(position))
    }

    pub fn modify(
        &mut self,
        id: OrderId,
        price: Ticks,
        qty: Lots,
    ) -> Result<(Outcome, Vec<Fill>), OrderError> {
        if qty.0 == 0 {
            return Err(OrderError::ZeroQuantity);
        }
        let position = self.find(id)?;
        let old = self.orders[position];
        if old.price == price && qty.0 <= old.qty.0 {
            self.orders[position].qty = qty;
            let outcome = Outcome {
                filled: Lots(0),
                resting: qty,
                cancelled: Lots(0),
            };
            return Ok((outcome, Vec::new()));
        }
        let mut without = self.clone();
        without.orders.remove(position);
        let step = without.after_limit(Order { price, qty, ..old })?;
        Ok(self.apply(step))
    }

    fn reject_bad_input(&self, id: OrderId, qty: Lots) -> Result<(), OrderError> {
        if qty.0 == 0 {
            return Err(OrderError::ZeroQuantity);
        }
        if self.find(id).is_ok() {
            return Err(OrderError::DuplicateOrderId(id));
        }
        Ok(())
    }

    fn find(&self, id: OrderId) -> Result<usize, OrderError> {
        self.orders
            .iter()
            .position(|order| order.id == id)
            .ok_or(OrderError::UnknownOrder(id))
    }

    fn apply(&mut self, (after, outcome, fills): Step) -> (Outcome, Vec<Fill>) {
        *self = after;
        (outcome, fills)
    }

    /// Plays the order on a copy and looks at the resulting level, instead of predicting the
    /// overflow up front as the real book does.
    fn after_limit(&self, order: Order) -> Result<Step, OrderError> {
        let mut after = self.clone();
        let (left, fills) = after.trade(order.id, order.side, Some(order.price), order.qty.0);
        if left > 0 {
            after.orders.push(Order {
                qty: Lots(left),
                ..order
            });
        }
        if after.total_at(order.side, order.price) > u128::from(u64::MAX) {
            return Err(OrderError::LevelQuantityOverflow(order.price));
        }
        let outcome = Outcome {
            filled: Lots(order.qty.0 - left),
            resting: Lots(left),
            cancelled: Lots(0),
        };
        Ok((after, outcome, fills))
    }

    pub fn total_at(&self, side: Side, price: Ticks) -> u128 {
        self.orders
            .iter()
            .filter(|order| order.side == side && order.price == price)
            .map(|order| u128::from(order.qty.0))
            .sum()
    }

    /// One trade per pass: scan everything for the best maker, trade, repeat.
    fn trade(
        &mut self,
        taker: OrderId,
        taker_side: Side,
        limit: Option<Ticks>,
        mut left: u64,
    ) -> (u64, Vec<Fill>) {
        let mut fills = Vec::new();
        while left > 0 {
            let mut best: Option<usize> = None;
            for (position, order) in self.orders.iter().enumerate() {
                let tradable = match (taker_side, order.side, limit) {
                    (Side::Buy, Side::Sell, Some(limit)) => order.price.0 <= limit.0,
                    (Side::Sell, Side::Buy, Some(limit)) => order.price.0 >= limit.0,
                    (Side::Buy, Side::Sell, None) | (Side::Sell, Side::Buy, None) => true,
                    _ => false,
                };
                // Strictly better only: at equal prices the earlier order stays chosen.
                let better = best.is_none_or(|best| match taker_side {
                    Side::Buy => order.price.0 < self.orders[best].price.0,
                    Side::Sell => order.price.0 > self.orders[best].price.0,
                });
                if tradable && better {
                    best = Some(position);
                }
            }
            let Some(position) = best else { break };
            let maker = self.orders[position];
            let qty = left.min(maker.qty.0);
            fills.push(Fill {
                maker: maker.id,
                taker,
                taker_side,
                price: maker.price,
                qty: Lots(qty),
            });
            left -= qty;
            if qty == maker.qty.0 {
                self.orders.remove(position);
            } else {
                self.orders[position].qty = Lots(maker.qty.0 - qty);
            }
        }
        (left, fills)
    }
}
