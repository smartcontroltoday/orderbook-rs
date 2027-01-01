# Architecture

```mermaid
flowchart TD
    caller[Caller] -->|submit_limit, submit_market, modify, cancel| matching
    matching["matching.rs<br/>rules: validation, priority, crossing"] --> book
    matching -->|appends fills| buffer["caller's Vec&lt;Fill&gt;"]
    book["book.rs<br/>BTreeMap of price levels per side,<br/>HashMap from id to slot"] --> queue
    queue["queue.rs<br/>FIFO queues linked inside one Vec"]
```

`order.rs` holds the value types. `matching.rs` decides what happens and never touches a queue.
`book.rs` and `queue.rs` store orders and know no trading rules. That split let the optimisation
replace the queues without changing `matching.rs`.

## Why one thread

The result of a book depends on the order of its operations: two orders that arrive in another
sequence give other trades. Operations on one instrument must therefore be applied one after
another, whatever the number of threads. Locks would only add cost and make the sequence depend on
the scheduler. With `&mut self` the compiler enforces a single writer, and the same input always gives
the same output, which is what makes replay and the property tests possible. An application with many
instruments can run one book per instrument on different threads, and feed each from a queue.

## Data structures

| Need | Structure | Cost |
|---|---|---|
| Best price, next price | `BTreeMap<Ticks, Queue>` per side | O(log levels) |
| Oldest order at a price | list head | O(1) |
| Find an order by id | `HashMap<OrderId, Slot>` | O(1) on average |
| Remove from the middle of a queue | doubly linked list in a `Vec` | O(1) |
| Level quantity | running total in the level | O(1) |

- **Arena.** The first version kept a `VecDeque` per level and searched it on every cancel; the profile in
  [docs/performance.md](docs/performance.md) led to this one. Large sweeps became slower in exchange. List links are indexes into one `Vec`, so there is no `unsafe` and no allocation per
  order once the `Vec` has grown. Freed slots are reused. The `Vec` never shrinks: memory stays at the
  level of the largest number of orders that rested at once.
- **`BTreeMap`.** An array indexed by price would be faster near the touch but needs a bounded price
  range, and the profile pointed elsewhere.
- **Standard hasher.** SipHash is not the fastest, but ids come from callers, and it resists ids chosen
  to collide.

## Integer prices and quantities

`Ticks(i64)` and `Lots(u64)` are separate types, so they cannot be swapped by mistake. The caller
converts from decimal prices with the instrument's tick size. The book compares prices but never
calculates with them, so they cannot overflow. Quantities only grow in one place, the total of a level.
An order that would push it past `u64::MAX` is rejected with `LevelQuantityOverflow` before anything
changes.

That check uses the full order quantity, before matching. This is exact: if an order crosses, its own
side has no level at its price (otherwise the book would already have been crossed), so the total it joins
is zero.

## Errors leave no trace

Every operation validates first and changes the book afterwards. A rejected modify leaves the order in
place with its priority. The error order is fixed (quantity, id, overflow) and the tests compare it.

## Fills go into the caller's buffer

Operations append to a `&mut Vec<Fill>` instead of returning a new one, so a caller can reuse a single
allocation. An operation returns `Outcome { filled, resting, cancelled }`, which always adds up to the
submitted quantity.

## No logging

The core emits no logs. It returns everything that happened, and the caller decides what to record.

## Testing

`tests/common/reference.rs` is a second order book: one `Vec` in arrival order, no levels, no totals, no
index. It finds each trade by scanning everything, and detects overflow by playing the order on a copy
and adding up the result. After every operation the tests compare the returned value or error, the fills in
order, and the complete resting state through every public query, and check that volume is conserved and
the book is not crossed.
