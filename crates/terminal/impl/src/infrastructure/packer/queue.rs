//! The Packer worker's two-priority queue.
//!
//! Admitted data work waits in FIFO order per priority: visible foreground
//! work first, then background work. The worker chooses the next item in one
//! place and runs it outside every queue lock. Control is not data: closing
//! is a side state beside the queues, never a queued item, and wakes a
//! sleeping worker once. Later cancellation and session protocols can add
//! their own side control here without placing it behind data slots.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, PoisonError};

use crate::infrastructure::render_loop::lock;

/// What kind of admitted work is being queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Priority {
    /// Visible foreground work; kept ahead of every background item.
    #[allow(dead_code)]
    Visible,
    /// Background work, including packing.
    Background,
}

struct Gate<T> {
    visible: VecDeque<T>,
    background: VecDeque<T>,
    /// The worker is waiting on the condition variable now.
    sleeping: bool,
    /// No more items will be accepted; accepted items still drain first.
    closed: bool,
}

impl<T> Gate<T> {
    fn new() -> Self {
        Self {
            visible: VecDeque::new(),
            background: VecDeque::new(),
            sleeping: false,
            closed: false,
        }
    }

    /// The one place that chooses the next work: visible ahead of
    /// background, FIFO within either priority.
    fn next(&mut self) -> Option<T> {
        match self.visible.pop_front() {
            Some(item) => Some(item),
            None => self.background.pop_front(),
        }
    }

    fn push(&mut self, priority: Priority, item: T) {
        match priority {
            Priority::Visible => self.visible.push_back(item),
            Priority::Background => self.background.push_back(item),
        }
    }
}

/// The shared priority queue and the worker's wake state.
pub(super) struct Queue<T> {
    gate: Mutex<Gate<T>>,
    wake: Condvar,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Queue<T> {
    pub(super) fn new() -> Self {
        Self {
            gate: Mutex::new(Gate::new()),
            wake: Condvar::new(),
        }
    }

    /// Accepts `item` at `priority` without waiting for the worker. Returns
    /// false only after `close`; the rejected item is dropped after the
    /// queue lock is released.
    pub(super) fn push(&self, priority: Priority, item: T) -> bool {
        let mut gate = lock(&self.gate);
        if gate.closed {
            drop(gate);
            drop(item);
            return false;
        }
        gate.push(priority, item);
        if gate.sleeping {
            gate.sleeping = false;
            self.wake.notify_one();
        }
        true
    }

    /// The next admitted item, waiting without polling while work is absent.
    /// A closed queue with no items returns `None`; accepted items are always
    /// drained first. The lock is released before the item is returned.
    pub(super) fn pop(&self) -> Option<T> {
        let mut gate = lock(&self.gate);
        loop {
            if let Some(item) = gate.next() {
                gate.sleeping = false;
                return Some(item);
            }
            if gate.closed {
                gate.sleeping = false;
                return None;
            }
            gate.sleeping = true;
            gate = self
                .wake
                .wait(gate)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Stops accepting work and wakes a sleeping worker; items already
    /// accepted remain queued for the worker to finish.
    pub(super) fn close(&self) {
        let mut gate = lock(&self.gate);
        gate.closed = true;
        if gate.sleeping {
            gate.sleeping = false;
            self.wake.notify_one();
        }
    }
}
