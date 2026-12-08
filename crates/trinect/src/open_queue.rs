//! "Abrir todas" of a group: the connections wait here and open a few at a
//! time, so a group of hundreds never starts hundreds of sessions at once
//! and a VNC server with a full queue is not flooded.

use std::collections::VecDeque;

/// Most sessions connecting at the same time while the queue opens.
pub const BATCH: usize = 5;

#[derive(Debug, Default)]
pub struct OpenQueue {
    waiting: VecDeque<String>,
    /// Connections handed out since the queue last started from empty.
    started: usize,
    total: usize,
}

impl OpenQueue {
    /// Adds the connections after those already waiting.
    pub fn push(&mut self, ids: Vec<String>) {
        if self.waiting.is_empty() {
            (self.started, self.total) = (0, 0);
        }
        self.total += ids.len();
        self.waiting.extend(ids);
    }

    /// The next connection to open while `connecting` sessions are still
    /// connecting; none while the batch is full.
    pub fn next(&mut self, connecting: usize) -> Option<String> {
        if connecting >= BATCH {
            return None;
        }
        let id = self.waiting.pop_front()?;
        self.started += 1;
        Some(id)
    }

    /// "Parar": the connections not started yet stay closed.
    pub fn stop(&mut self) {
        self.waiting.clear();
    }

    /// Started and total while some connection still waits.
    pub fn progress(&self) -> Option<(usize, usize)> {
        (!self.waiting.is_empty()).then_some((self.started, self.total))
    }

    /// Some connection of this round already opened, so later ones should
    /// not take the screen from what the user is looking at.
    pub fn underway(&self) -> bool {
        self.started > 0 && !self.waiting.is_empty()
    }
}

/// More than `above` connections ask before opening; 0 never asks.
pub fn asks_first(count: usize, above: usize) -> bool {
    above > 0 && count > above
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("c{index}")).collect()
    }

    #[test]
    fn never_more_than_a_batch_connecting() {
        let mut queue = OpenQueue::default();
        queue.push(ids(12));
        let mut connecting = 0;
        while queue.next(connecting).is_some() {
            connecting += 1;
        }
        assert_eq!(connecting, BATCH);
        assert_eq!(queue.progress(), Some((BATCH, 12)));
        assert!(queue.underway());

        // Two sessions finish: two more start, and no more.
        connecting -= 2;
        while queue.next(connecting).is_some() {
            connecting += 1;
        }
        assert_eq!(connecting, BATCH);
        assert_eq!(queue.progress(), Some((BATCH + 2, 12)));
    }

    #[test]
    fn the_queue_empties_in_order_and_starts_over() {
        let mut queue = OpenQueue::default();
        queue.push(ids(3));
        let opened: Vec<String> = std::iter::from_fn(|| queue.next(0)).collect();
        assert_eq!(opened, ids(3));
        assert_eq!(queue.progress(), None);
        assert!(!queue.underway());
        queue.push(ids(7));
        assert_eq!(queue.progress(), Some((0, 7)), "a new round counts from zero");
    }

    #[test]
    fn stop_keeps_the_rest_closed() {
        let mut queue = OpenQueue::default();
        queue.push(ids(20));
        assert!(queue.next(0).is_some());
        queue.stop();
        assert_eq!(queue.next(0), None);
        assert_eq!(queue.progress(), None);
    }

    #[test]
    fn asks_only_above_the_limit() {
        assert!(!asks_first(10, 10));
        assert!(asks_first(11, 10));
        assert!(!asks_first(500, 0), "0 turns the question off");
    }
}
