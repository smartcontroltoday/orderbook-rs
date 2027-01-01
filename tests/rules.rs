//! The trading rules, one test per documented decision.

use orderbook::{
    Fill, LevelView, Lots, Order, OrderBook, OrderError, OrderId, Outcome, Side, Ticks,
};

use Side::{Buy, Sell};

/// A book plus the fills of the last operation.
#[derive(Default)]
struct Desk {
    book: OrderBook,
    fills: Vec<Fill>,
}

impl Desk {
    fn limit(&mut self, id: u64, side: Side, price: i64, qty: u64) -> Result<Outcome, OrderError> {
        self.fills.clear();
        self.book
            .submit_limit(OrderId(id), side, Ticks(price), Lots(qty), &mut self.fills)
    }

    fn market(&mut self, id: u64, side: Side, qty: u64) -> Result<Outcome, OrderError> {
        self.fills.clear();
        self.book
            .submit_market(OrderId(id), side, Lots(qty), &mut self.fills)
    }

    fn modify(&mut self, id: u64, price: i64, qty: u64) -> Result<Outcome, OrderError> {
        self.fills.clear();
        self.book
            .modify(OrderId(id), Ticks(price), Lots(qty), &mut self.fills)
    }

    fn cancel(&mut self, id: u64) -> Result<Order, OrderError> {
        self.book.cancel(OrderId(id))
    }

    /// `(maker, price, qty)` of the last operation's fills.
    fn trades(&self) -> Vec<(u64, i64, u64)> {
        self.fills
            .iter()
            .map(|fill| (fill.maker.0, fill.price.0, fill.qty.0))
            .collect()
    }

    /// `(id, qty)` of a level's queue, oldest first.
    fn queue(&self, side: Side, price: i64) -> Vec<(u64, u64)> {
        self.book
            .orders_at(side, Ticks(price))
            .map(|order| (order.id.0, order.qty.0))
            .collect()
    }

    /// `(price, total, orders)` of a side, best first.
    fn depth(&self, side: Side) -> Vec<(i64, u64, usize)> {
        self.book
            .depth(side)
            .map(|level| (level.price.0, level.qty.0, level.orders))
            .collect()
    }
}

fn outcome(filled: u64, resting: u64, cancelled: u64) -> Result<Outcome, OrderError> {
    Ok(Outcome {
        filled: Lots(filled),
        resting: Lots(resting),
        cancelled: Lots(cancelled),
    })
}

#[test]
fn better_price_first_then_older_order_first() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 102, 5).unwrap();
    desk.limit(2, Sell, 101, 5).unwrap();
    desk.limit(3, Sell, 101, 5).unwrap();

    assert_eq!(desk.limit(4, Buy, 102, 12), outcome(12, 0, 0));
    assert_eq!(desk.trades(), [(2, 101, 5), (3, 101, 5), (1, 102, 2)]);
    assert_eq!(desk.queue(Sell, 102), [(1, 3)]);
}

#[test]
fn bids_match_from_the_highest_price() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 98, 5).unwrap();
    desk.limit(2, Buy, 99, 5).unwrap();

    assert_eq!(desk.limit(3, Sell, 98, 7), outcome(7, 0, 0));
    assert_eq!(desk.trades(), [(2, 99, 5), (1, 98, 2)]);
}

#[test]
fn limit_order_rests_what_it_cannot_trade_within_its_limit() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    desk.limit(2, Sell, 103, 5).unwrap();

    assert_eq!(desk.limit(3, Buy, 102, 8), outcome(5, 3, 0));
    assert_eq!(desk.depth(Buy), [(102, 3, 1)]);
    assert_eq!(desk.depth(Sell), [(103, 5, 1)]);
    assert_eq!(
        desk.fills,
        [Fill {
            maker: OrderId(1),
            taker: OrderId(3),
            taker_side: Buy,
            price: Ticks(101),
            qty: Lots(5),
        }]
    );
}

#[test]
fn partly_filled_maker_keeps_its_place() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    desk.limit(2, Sell, 101, 5).unwrap();
    desk.market(3, Buy, 2).unwrap();
    desk.market(4, Buy, 4).unwrap();
    assert_eq!(desk.trades(), [(1, 101, 3), (2, 101, 1)]);
}

#[test]
fn market_order_on_an_empty_book_is_accepted_and_fully_cancelled() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap(); // own side only
    assert_eq!(desk.market(2, Buy, 7), outcome(0, 0, 7));
    assert!(desk.fills.is_empty());
    assert_eq!(desk.book.len(), 1);
}

#[test]
fn market_order_on_a_thin_book_fills_partly_and_never_rests() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 2).unwrap();
    desk.limit(2, Sell, i64::MAX, 3).unwrap();
    assert_eq!(desk.market(3, Buy, 9), outcome(5, 0, 4));
    assert_eq!(desk.trades(), [(1, 101, 2), (2, i64::MAX, 3)]);
    assert!(desk.book.is_empty());
}

#[test]
fn zero_quantity_is_rejected_before_the_id_is_checked() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap();
    assert_eq!(desk.limit(1, Buy, 99, 0), Err(OrderError::ZeroQuantity));
    assert_eq!(desk.market(1, Sell, 0), Err(OrderError::ZeroQuantity));
    assert_eq!(desk.modify(1, 99, 0), Err(OrderError::ZeroQuantity));
    assert_eq!(desk.modify(77, 99, 0), Err(OrderError::ZeroQuantity));
    assert_eq!(desk.queue(Buy, 99), [(1, 5)]);
}

#[test]
fn id_of_a_resting_order_is_rejected_and_nothing_trades() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    let duplicate = Err(OrderError::DuplicateOrderId(OrderId(1)));
    assert_eq!(desk.limit(1, Buy, 101, 5), duplicate);
    assert_eq!(desk.market(1, Buy, 5), duplicate);
    assert!(desk.fills.is_empty());
    assert_eq!(desk.queue(Sell, 101), [(1, 5)]);
}

#[test]
fn id_can_be_reused_once_its_order_is_filled_or_cancelled() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    desk.market(2, Buy, 5).unwrap();
    assert_eq!(desk.limit(1, Buy, 99, 3), outcome(0, 3, 0));
    desk.cancel(1).unwrap();
    assert_eq!(desk.limit(1, Sell, 105, 4), outcome(0, 4, 0));
    // A market order never rests, so its id is free at once.
    assert_eq!(desk.limit(2, Buy, 98, 1), outcome(0, 1, 0));
}

#[test]
fn cancel_returns_the_open_quantity_and_only_works_once() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    desk.market(2, Buy, 2).unwrap();
    assert_eq!(desk.cancel(1).unwrap().qty, Lots(3));
    let unknown = Err(OrderError::UnknownOrder(OrderId(1)));
    assert_eq!(desk.cancel(1), unknown);
    assert!(desk.book.is_empty());
    assert_eq!(desk.book.best(Sell), None);
}

#[test]
fn filled_order_cannot_be_cancelled_or_modified() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    desk.market(2, Buy, 5).unwrap();
    assert_eq!(desk.cancel(1), Err(OrderError::UnknownOrder(OrderId(1))));
    assert_eq!(
        desk.modify(1, 101, 5),
        Err(OrderError::UnknownOrder(OrderId(1)))
    );
}

#[test]
fn cancel_from_the_middle_keeps_the_order_of_the_others() {
    let mut desk = Desk::default();
    for id in 1..=4 {
        desk.limit(id, Buy, 99, id).unwrap();
    }
    desk.cancel(2).unwrap();
    assert_eq!(desk.queue(Buy, 99), [(1, 1), (3, 3), (4, 4)]);
    assert_eq!(desk.depth(Buy), [(99, 8, 3)]);
}

#[test]
fn modify_keeps_priority_for_the_same_or_a_lower_quantity() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap();
    desk.limit(2, Buy, 99, 5).unwrap();
    assert_eq!(desk.modify(1, 99, 5), outcome(0, 5, 0));
    assert_eq!(desk.modify(1, 99, 3), outcome(0, 3, 0));
    assert_eq!(desk.queue(Buy, 99), [(1, 3), (2, 5)]);
    assert_eq!(desk.depth(Buy), [(99, 8, 2)]);
}

#[test]
fn modify_loses_priority_for_a_higher_quantity() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap();
    desk.limit(2, Buy, 99, 5).unwrap();
    assert_eq!(desk.modify(1, 99, 6), outcome(0, 6, 0));
    assert_eq!(desk.queue(Buy, 99), [(2, 5), (1, 6)]);
}

#[test]
fn modify_loses_priority_for_a_new_price_even_when_moved_back() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap();
    desk.limit(2, Buy, 99, 5).unwrap();
    desk.limit(3, Buy, 98, 5).unwrap();
    desk.modify(1, 98, 2).unwrap();
    assert_eq!(desk.queue(Buy, 98), [(3, 5), (1, 2)]);
    desk.modify(1, 99, 2).unwrap();
    assert_eq!(desk.queue(Buy, 99), [(2, 5), (1, 2)]);
}

#[test]
fn modify_sets_the_open_quantity_not_the_original_one() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 10).unwrap();
    desk.market(2, Buy, 4).unwrap();
    // 6 are open. 8 is below the original 10 but above 6, so this is an increase.
    desk.limit(3, Sell, 101, 1).unwrap();
    assert_eq!(desk.modify(1, 101, 8), outcome(0, 8, 0));
    assert_eq!(desk.queue(Sell, 101), [(3, 1), (1, 8)]);
}

#[test]
fn modify_that_crosses_trades_as_taker_at_maker_prices() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap();
    desk.limit(2, Sell, 101, 3).unwrap();
    desk.limit(3, Sell, 102, 4).unwrap();

    assert_eq!(desk.modify(1, 101, 5), outcome(3, 2, 0));
    assert_eq!(desk.trades(), [(2, 101, 3)]);
    assert_eq!(desk.fills[0].taker, OrderId(1));
    assert_eq!(desk.queue(Buy, 101), [(1, 2)]);

    // A full fill takes the order out of the book.
    assert_eq!(desk.modify(1, 102, 2), outcome(2, 0, 0));
    assert_eq!(desk.book.order(OrderId(1)), None);
    assert_eq!(desk.depth(Sell), [(102, 2, 1)]);
}

#[test]
fn level_total_may_reach_the_maximum_but_not_pass_it() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, u64::MAX - 1).unwrap();
    desk.limit(2, Buy, 99, 1).unwrap();
    let overflow = Err(OrderError::LevelQuantityOverflow(Ticks(99)));
    assert_eq!(desk.limit(3, Buy, 99, 1), overflow);
    assert_eq!(desk.depth(Buy), [(99, u64::MAX, 2)]);
    // Another price has its own total.
    assert_eq!(desk.limit(3, Buy, 98, 1), outcome(0, 1, 0));
    // A failed modify leaves the order where it was, with its priority.
    assert_eq!(desk.modify(3, 99, 1), overflow);
    assert_eq!(desk.modify(1, 99, u64::MAX), overflow);
    assert_eq!(desk.queue(Buy, 99), [(1, u64::MAX - 1), (2, 1)]);
    assert_eq!(desk.queue(Buy, 98), [(3, 1)]);
}

#[test]
fn modify_overflow_check_does_not_count_the_old_quantity() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, u64::MAX - 10).unwrap();
    desk.limit(2, Buy, 99, 4).unwrap();
    assert_eq!(
        desk.modify(1, 99, u64::MAX - 4),
        outcome(0, u64::MAX - 4, 0)
    );
    assert_eq!(desk.depth(Buy), [(99, u64::MAX, 2)]);
}

#[test]
fn order_of_maximum_size_sweeps_without_overflow() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, u64::MAX).unwrap();
    desk.limit(2, Sell, 102, u64::MAX).unwrap();
    assert_eq!(desk.market(3, Buy, u64::MAX), outcome(u64::MAX, 0, 0));
    assert_eq!(desk.limit(4, Buy, 103, u64::MAX), outcome(u64::MAX, 0, 0));
    assert!(desk.book.is_empty());
}

#[test]
fn self_matching_is_allowed_because_orders_have_no_owner() {
    // The same trader's two orders are indistinguishable from anyone else's: they trade.
    let mut desk = Desk::default();
    desk.limit(1, Sell, 101, 5).unwrap();
    assert_eq!(desk.limit(2, Buy, 101, 5), outcome(5, 0, 0));
    assert_eq!(desk.trades(), [(1, 101, 5)]);
}

#[test]
fn modified_order_never_trades_with_itself() {
    let mut desk = Desk::default();
    desk.limit(1, Buy, 99, 5).unwrap();
    assert_eq!(desk.modify(1, 200, 9), outcome(0, 9, 0));
    assert!(desk.fills.is_empty());
}

#[test]
fn negative_zero_and_extreme_prices_are_ordinary_prices() {
    let mut desk = Desk::default();
    desk.limit(1, Sell, 0, 1).unwrap();
    desk.limit(2, Sell, -5, 1).unwrap();
    desk.limit(3, Buy, i64::MIN, 1).unwrap();
    assert_eq!(desk.limit(4, Buy, i64::MAX, 2), outcome(2, 0, 0));
    assert_eq!(desk.trades(), [(2, -5, 1), (1, 0, 1)]);
    let best = LevelView {
        price: Ticks(i64::MIN),
        qty: Lots(1),
        orders: 1,
    };
    assert_eq!(desk.book.best(Buy), Some(best));
}

#[test]
fn fills_are_appended_to_the_callers_buffer() {
    let mut book = OrderBook::new();
    let mut fills = Vec::new();
    for id in [1, 2] {
        book.submit_limit(OrderId(id), Sell, Ticks(101), Lots(1), &mut fills)
            .unwrap();
        book.submit_market(OrderId(9), Buy, Lots(1), &mut fills)
            .unwrap();
    }
    let makers: Vec<u64> = fills.iter().map(|fill| fill.maker.0).collect();
    assert_eq!(makers, [1, 2]);
}
