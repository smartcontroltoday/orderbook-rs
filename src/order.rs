//! Value types: identifiers, integer prices and quantities, fills and errors.

use std::fmt;

use thiserror::Error;

/// A price as a whole number of ticks.
///
/// Any `i64` is a valid price, zero and negative included (spreads and some futures trade there).
/// The book only compares prices and never does arithmetic on them, so they cannot overflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticks(pub i64);

/// A quantity as a whole number of lots.
///
/// Zero is representable (an [`Outcome`] can have nothing left) but is rejected in orders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lots(pub u64);

impl Lots {
    /// No lots.
    pub const ZERO: Self = Self(0);

    /// True for a quantity of zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Adds two quantities; `None` if the sum does not fit in a `u64`.
    #[must_use]
    pub const fn checked_add(self, other: Self) -> Option<Self> {
        match self.0.checked_add(other.0) {
            Some(sum) => Some(Self(sum)),
            None => None,
        }
    }

    /// Subtracts a quantity that is known to be part of this one. Every caller takes `part` from
    /// a `min` with `self` or from a total that contains it.
    pub(crate) const fn minus_part(self, part: Self) -> Self {
        debug_assert!(part.0 <= self.0);
        Self(self.0 - part.0)
    }
}

/// Identifier chosen by the caller. It must differ from the ids of all orders resting now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OrderId(pub u64);

/// Side of an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Buys; rests among the bids, where the highest price is best.
    Buy,
    /// Sells; rests among the asks, where the lowest price is best.
    Sell,
}

impl Side {
    /// The side this one trades against.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Buy => Self::Sell,
            Self::Sell => Self::Buy,
        }
    }

    /// True if an order on this side with limit `limit` accepts a trade at `price`.
    #[must_use]
    pub const fn accepts(self, limit: Ticks, price: Ticks) -> bool {
        match self {
            Self::Buy => price.0 <= limit.0,
            Self::Sell => price.0 >= limit.0,
        }
    }
}

/// An order resting in the book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    /// Identifier.
    pub id: OrderId,
    /// Side.
    pub side: Side,
    /// Limit price.
    pub price: Ticks,
    /// Open (not yet filled) quantity; never zero.
    pub qty: Lots,
}

/// One trade between a resting order (maker) and an incoming one (taker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    /// The resting order.
    pub maker: OrderId,
    /// The incoming order.
    pub taker: OrderId,
    /// Side of the taker.
    pub taker_side: Side,
    /// Trade price, always the limit price of the maker.
    pub price: Ticks,
    /// Traded quantity; never zero.
    pub qty: Lots,
}

/// What happened to the quantity of an accepted order.
///
/// `filled + resting + cancelled` is always the submitted quantity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Traded immediately.
    pub filled: Lots,
    /// Left in the book (limit orders only).
    pub resting: Lots,
    /// Dropped because no liquidity was left (market orders only).
    pub cancelled: Lots,
}

/// Why an operation was rejected. A rejected operation changes nothing and reports no fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OrderError {
    /// Quantity zero in a new order or a modify.
    #[error("quantity must be at least one lot")]
    ZeroQuantity,
    /// The id belongs to an order that is resting now.
    #[error("order {0} is already in the book")]
    DuplicateOrderId(OrderId),
    /// No resting order has this id: never seen, filled, or cancelled.
    #[error("order {0} is not in the book")]
    UnknownOrder(OrderId),
    /// The total quantity of a price level would not fit in a `u64`.
    #[error("total quantity at price {0} would overflow")]
    LevelQuantityOverflow(Ticks),
}

impl fmt::Display for Ticks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for Lots {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for OrderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
