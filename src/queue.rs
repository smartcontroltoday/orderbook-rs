//! FIFO queues as doubly linked lists inside one shared `Vec`.
//!
//! A queue entry is found by its slot number, so it can be unlinked from the middle in constant
//! time. Links are indexes, not pointers, which keeps the code free of `unsafe`.

use crate::order::{Lots, Order};

/// Index of an order in the [`Arena`], stable while the order rests.
pub(crate) type Slot = usize;

/// Marks the end of a list.
const NIL: Slot = Slot::MAX;

#[derive(Debug, Clone)]
struct Node {
    order: Order,
    previous: Slot,
    next: Slot,
}

/// Storage for the orders of all queues. Freed slots are reused, so its size is the largest number
/// of orders that ever rested at the same time.
#[derive(Debug, Clone, Default)]
pub(crate) struct Arena {
    nodes: Vec<Node>,
    free: Vec<Slot>,
}

/// The orders at one price, oldest first. An empty queue is never stored in the book.
#[derive(Debug, Clone)]
pub(crate) struct Queue {
    pub(crate) total: Lots,
    pub(crate) len: usize,
    head: Slot,
    tail: Slot,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            total: Lots::ZERO,
            len: 0,
            head: NIL,
            tail: NIL,
        }
    }
}

impl Queue {
    /// The oldest order.
    pub(crate) fn front(&self) -> Option<Slot> {
        (self.head != NIL).then_some(self.head)
    }
}

impl Arena {
    pub(crate) fn order(&self, slot: Slot) -> &Order {
        &self.nodes[slot].order
    }

    /// Appends an order. The caller has checked that the total does not overflow.
    pub(crate) fn push_back(&mut self, queue: &mut Queue, order: Order) -> Slot {
        let node = Node {
            order,
            previous: queue.tail,
            next: NIL,
        };
        let slot = if let Some(slot) = self.free.pop() {
            self.nodes[slot] = node;
            slot
        } else {
            self.nodes.push(node);
            self.nodes.len() - 1
        };
        if queue.tail == NIL {
            queue.head = slot;
        } else {
            self.nodes[queue.tail].next = slot;
        }
        queue.tail = slot;
        queue.len += 1;
        queue.total = Lots(queue.total.0 + order.qty.0);
        slot
    }

    /// Takes an order out of its queue, wherever it is, and frees its slot.
    pub(crate) fn unlink(&mut self, queue: &mut Queue, slot: Slot) -> Order {
        let Node {
            order,
            previous,
            next,
        } = self.nodes[slot];
        if previous == NIL {
            queue.head = next;
        } else {
            self.nodes[previous].next = next;
        }
        if next == NIL {
            queue.tail = previous;
        } else {
            self.nodes[next].previous = previous;
        }
        queue.len -= 1;
        queue.total = queue.total.minus_part(order.qty);
        self.free.push(slot);
        order
    }

    /// Takes `part` lots off an order without moving it.
    pub(crate) fn reduce(&mut self, queue: &mut Queue, slot: Slot, part: Lots) {
        let order = &mut self.nodes[slot].order;
        order.qty = order.qty.minus_part(part);
        queue.total = queue.total.minus_part(part);
    }

    /// The orders of a queue, oldest first.
    pub(crate) fn iter(&self, queue: &Queue) -> impl Iterator<Item = Order> + '_ {
        let mut slot = queue.head;
        std::iter::from_fn(move || {
            let node = self.nodes.get(slot)?; // `NIL` is out of range
            slot = node.next;
            Some(node.order)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::{OrderId, Side, Ticks};

    #[test]
    fn freed_slots_are_reused() {
        let mut arena = Arena::default();
        let mut queue = Queue::default();
        let order = |id| Order {
            id: OrderId(id),
            side: Side::Buy,
            price: Ticks(1),
            qty: Lots(1),
        };
        for id in 0..1_000 {
            let first = arena.push_back(&mut queue, order(id));
            let second = arena.push_back(&mut queue, order(id + 1));
            arena.unlink(&mut queue, first);
            assert_eq!(queue.front(), Some(second));
            arena.unlink(&mut queue, second);
        }
        assert_eq!(arena.nodes.len(), 2);
        assert_eq!((queue.len, queue.total), (0, Lots::ZERO));
        assert_eq!(queue.front(), None);
    }
}
