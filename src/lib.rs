//! A single-threaded price-time priority limit order book.
//!
//! Prices are integer [`Ticks`], quantities are integer [`Lots`]. The book knows nothing about
//! clocks, accounts or instruments: time priority is the order of the calls.
//!
//! ```
//! use orderbook::{Fill, Lots, OrderBook, OrderId, Side, Ticks};
//!
//! let mut book = OrderBook::new();
//! let mut fills = Vec::new();
//! book.submit_limit(OrderId(1), Side::Sell, Ticks(101), Lots(5), &mut fills)?;
//! let outcome = book.submit_limit(OrderId(2), Side::Buy, Ticks(102), Lots(8), &mut fills)?;
//!
//! assert_eq!((outcome.filled, outcome.resting), (Lots(5), Lots(3)));
//! assert_eq!(fills[0].price, Ticks(101)); // the resting order sets the price
//! assert_eq!(book.best(Side::Buy).map(|level| level.price), Some(Ticks(102)));
//! # Ok::<(), orderbook::OrderError>(())
//! ```

mod book;
mod matching;
mod order;
mod queue;

pub use book::{LevelView, OrderBook};
pub use order::{Fill, Lots, Order, OrderError, OrderId, Outcome, Side, Ticks};
