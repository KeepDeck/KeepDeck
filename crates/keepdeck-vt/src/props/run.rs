//! The step runner: an emulator driven by a case's steps, with the grid
//! invariants checked after every one.

use std::collections::BTreeSet;

use super::streams::Step;
use crate::{LineNo, MouseEvent, Setup, VtEmulator};

pub(crate) struct Run {
    pub(crate) em: VtEmulator,
    /// The main buffer's first line number after the last step with no
    /// lines set aside.
    first: u64,
}

impl Run {
    pub(crate) fn new(setup: Setup) -> Self {
        let em = VtEmulator::new(setup);
        let first = em.check(0).unwrap_or(0);
        Self { em, first }
    }

    /// Applies `step`, then checks every invariant: the first broken one is
    /// the error.
    pub(crate) fn step(&mut self, step: &Step) -> Result<(), String> {
        match step {
            Step::Bytes(bytes) => feed(&mut self.em, bytes)?,
            Step::Resize(size) => {
                let view = self.em.view();
                let (cols, rows) = size.unwrap_or((view.cols(), view.visible_rows()));
                self.em.resize(cols, rows);
            }
            Step::Focus(focused) => self.em.set_focused(*focused),
            Step::EndSync => self.em.end_synchronized_update(),
            Step::Mouse(event) => {
                let event = self.on_screen(event);
                self.em.report_mouse(&event);
            }
            Step::Wheel(event, lines) => {
                let event = self.on_screen(event);
                self.em.wheel(&event, *lines);
            }
            Step::Take => self.take()?,
        }
        self.first = self.em.check(self.first)?;
        Ok(())
    }

    /// `event` with its cell taken onto the screen.
    fn on_screen(&self, event: &MouseEvent) -> MouseEvent {
        let view = self.em.view();
        MouseEvent {
            col: event.col % view.cols(),
            row: event.row % view.visible_rows(),
            ..*event
        }
    }

    /// Takes the queues: the changed lines are held ones, sorted, and a
    /// second take finds every queue empty.
    fn take(&mut self) -> Result<(), String> {
        self.em.take_responses();
        self.em.take_facts();
        let changes = self.em.take_changes();
        let view = self.em.view();
        let held: BTreeSet<LineNo> = view.rows(0..view.held()).map(|row| row.id.line).collect();
        if changes.lines.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(format!("changed lines not sorted: {:?}", changes.lines));
        }
        if let Some(line) = changes.lines.iter().find(|line| !held.contains(line)) {
            return Err(format!("changed line {} is not held", line.0));
        }
        let again = self.em.take_changes();
        if !self.em.take_responses().is_empty()
            || !self.em.take_facts().is_empty()
            || again.all
            || !again.lines.is_empty()
        {
            return Err("a queue kept something past its take".to_string());
        }
        Ok(())
    }
}

/// Feeds `bytes` through `process` until all are read: each call on input
/// left reads at least one byte and no more than are left.
pub(crate) fn feed(em: &mut VtEmulator, mut bytes: &[u8]) -> Result<(), String> {
    while !bytes.is_empty() {
        let taken = em.process(bytes).unwrap_or(bytes.len());
        if taken == 0 || taken > bytes.len() {
            return Err(format!("process read {taken} of {} bytes", bytes.len()));
        }
        bytes = &bytes[taken..];
    }
    Ok(())
}
