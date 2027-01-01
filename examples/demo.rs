//! A short scripted session that prints each operation, its fills and the book.

use orderbook::{Fill, Lots, OrderBook, OrderError, OrderId, Outcome, Side, Ticks};

fn main() -> Result<(), OrderError> {
    let mut book = OrderBook::new();
    let mut fills = Vec::new();

    println!("Four resting orders");
    for (id, side, price, qty) in [
        (1, Side::Sell, 102, 5),
        (2, Side::Sell, 101, 4),
        (3, Side::Sell, 101, 6),
        (4, Side::Buy, 99, 8),
    ] {
        book.submit_limit(OrderId(id), side, Ticks(price), Lots(qty), &mut fills)?;
    }
    show(&book);

    println!("\nOrder 2 gets smaller (keeps its place), order 5 buys 7 at 101");
    book.modify(OrderId(2), Ticks(101), Lots(3), &mut fills)?;
    let outcome = book.submit_limit(OrderId(5), Side::Buy, Ticks(101), Lots(7), &mut fills)?;
    report(outcome, &mut fills);
    show(&book);

    println!("\nOrder 4 moves from 99 to 102 and trades as a taker, the rest of it rests");
    let outcome = book.modify(OrderId(4), Ticks(102), Lots(9), &mut fills)?;
    report(outcome, &mut fills);
    show(&book);

    println!("\nA market sell of 10 finds only 2 lots");
    let outcome = book.submit_market(OrderId(6), Side::Sell, Lots(10), &mut fills)?;
    report(outcome, &mut fills);

    println!("\nCancelling order 4 now fails");
    if let Err(error) = book.cancel(OrderId(4)) {
        println!("  error: {error}");
    }
    Ok(())
}

fn report(outcome: Outcome, fills: &mut Vec<Fill>) {
    for fill in fills.drain(..) {
        println!(
            "  trade: {} lots at {}, resting order {}, incoming order {}",
            fill.qty, fill.price, fill.maker, fill.taker
        );
    }
    println!(
        "  filled {}, resting {}, cancelled {}",
        outcome.filled, outcome.resting, outcome.cancelled
    );
}

fn show(book: &OrderBook) {
    let asks: Vec<_> = book.depth(Side::Sell).collect();
    let rows = asks.iter().rev().map(|level| (Side::Sell, level.price));
    let bids = book.depth(Side::Buy).map(|level| (Side::Buy, level.price));
    for (side, price) in rows.chain(bids) {
        let queue: Vec<String> = book
            .orders_at(side, price)
            .map(|order| format!("#{}x{}", order.id, order.qty))
            .collect();
        let name = if side == Side::Buy { "bid" } else { "ask" };
        println!("  {name} {price}: {}", queue.join(" "));
    }
}
