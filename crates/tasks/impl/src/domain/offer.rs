//! What a picker shows of a board: the tasks it offers, and those the change
//! would refuse, each with why — so none it might be asked for is missing
//! without a word. Whether a task passes is asked of the change's own rule.

use std::sync::Arc;

use super::model::Task;
use super::refusal::TaskRefusal;

/// The tasks one pick shows, both parts in the order they came.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer<'a> {
    /// What the change would take.
    pub taken: Vec<&'a Arc<Task>>,
    /// What it would not, and why.
    pub refused: Vec<(&'a Arc<Task>, TaskRefusal)>,
}

impl<'a> Offer<'a> {
    /// `tasks` parted by what is wrong with each, or nothing.
    pub fn of(tasks: impl Iterator<Item = &'a Arc<Task>>, problem: impl Fn(&'a Task) -> Option<TaskRefusal>) -> Offer<'a> {
        let mut offer = Offer::default();
        for task in tasks {
            match problem(task) {
                None => offer.taken.push(task),
                Some(refusal) => offer.refused.push((task, refusal)),
            }
        }
        offer
    }
}
