//! Seat a view by walking from its anchor, without preparing history counts.

use keepdeck_vt::{Need, RenderView, RowId, Seek, SeekFrom, SeekResult};

use super::{row_shift, Draw, Position, Seated, SCROLL_BOTTOM_EPSILON};

/// The last row when the person started moving away from Follow. Its
/// identity survives a delayed draw and a restart at another width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tail {
    position: RowId,
    wipes: u64,
}

impl Tail {
    pub(crate) fn at(screen: &RenderView<'_>, wipes: u64) -> Option<Self> {
        match screen.step(SeekFrom::Last, 0) {
            SeekResult::Reached { position, .. } => Some(Self { position, wipes }),
            _ => None,
        }
    }
}

pub(crate) enum Outcome {
    /// A thumb jump or search placement still needs the indexed seat.
    Absolute,
    Ready(Seated),
    Need { need: Need, progress: Progress },
}

/// Keep the original move separate from the distance left in a suspended
/// step. Losing that step restarts the move, even during the bottom check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Progress {
    movement: Movement,
    phase: Phase,
    resume: Seek,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Movement {
    from: SeekFrom,
    wipes: u64,
    by: i64,
    into: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Move,
    Bottom { top: RowId, into: f64, by: i64 },
}

/// Start or continue the same draw at the same width. Only the eventual
/// `Seated` accounts for the points owed by the view.
pub(crate) fn seat(
    screen: &RenderView<'_>,
    draw: &Draw,
    wipes: u64,
    tail: Option<Tail>,
    progress: Option<Progress>,
) -> Outcome {
    if draw.jump.is_some() || draw.reveal.is_some() || draw.stays_revealed() {
        return Outcome::Absolute;
    }

    let rows = i64::from(draw.rows).max(1);
    let row_pt = draw.metrics.and_then(|metrics| metrics.row_pt());
    let follow = || Outcome::Ready(draw.seated(Position::Follow));
    let start = |from, into, seen| {
        let (by, into) = row_shift(into, draw.by, row_pt);
        let by = if from == SeekFrom::Last {
            // The last row is rows - 1 below the top of the newest window.
            if by >= 0 {
                return None;
            }
            by.saturating_sub(rows - 1)
        } else {
            by
        };
        Some(Movement {
            from,
            wipes: seen,
            by,
            into,
        })
    };

    let (mut movement, mut phase, mut resume) = match progress {
        Some(progress) => (progress.movement, progress.phase, Some(progress.resume)),
        None => {
            let movement = match draw.position {
                Position::Follow => start(SeekFrom::Last, 0.0, wipes).map(|mut movement| {
                    if let Some(tail) = tail {
                        movement.from = SeekFrom::Row(tail.position);
                        movement.wipes = tail.wipes;
                    }
                    movement
                }),
                Position::Pinned {
                    top, into, wipes, ..
                } => start(SeekFrom::Row(top), into, wipes),
            };
            let Some(movement) = movement else {
                return follow();
            };
            (movement, Phase::Move, None)
        }
    };

    loop {
        let (from, by) = match phase {
            Phase::Move => (movement.from, movement.by),
            Phase::Bottom { top, by, .. } => (SeekFrom::Row(top), by),
        };
        let step = if let Some(seek) = resume.take() {
            // A newer continuation can survive eviction of the candidate.
            if matches!(phase, Phase::Bottom { top, .. } if top.line < screen.first()) {
                phase = Phase::Move;
                continue;
            }
            match screen.resume_step(seek) {
                SeekResult::Lost => {
                    phase = Phase::Move;
                    continue;
                }
                result => result,
            }
        } else {
            screen.step(from, by)
        };
        match step {
            SeekResult::Need { need, resume } => {
                // Only a wait needs to freeze the tail. The live screen
                // always holds its last row, even with history on disk.
                if movement.from == SeekFrom::Last {
                    if let Some(tail) = Tail::at(screen, wipes) {
                        movement.from = SeekFrom::Row(tail.position);
                    }
                }
                return Outcome::Need {
                    need,
                    progress: Progress {
                        movement,
                        phase,
                        resume,
                    },
                };
            }
            SeekResult::Empty => return follow(),
            SeekResult::Lost => {
                // The original line itself is gone. Start the entire scroll
                // at the new bottom after a wipe, or at the oldest held row.
                let from = if wipes > movement.wipes {
                    SeekFrom::Last
                } else {
                    SeekFrom::First
                };
                let Some(restarted) = start(from, 0.0, wipes) else {
                    return follow();
                };
                movement = restarted;
                phase = Phase::Move;
            }
            SeekResult::Reached {
                position, moved, ..
            } => match phase {
                Phase::Move => {
                    // A shorter upward step passed the top. Landing on the
                    // first row exactly still keeps its fractional offset.
                    let into = if moved > by { 0.0 } else { movement.into };
                    // A full window plus the rows within the bottom
                    // tolerance must fit *after* the candidate to pin it.
                    let extra = row_pt.map_or(0, |height| {
                        ((into + SCROLL_BOTTOM_EPSILON) / height).floor() as i64
                    });
                    phase = Phase::Bottom {
                        top: position,
                        into,
                        by: rows.saturating_add(extra),
                    };
                }
                Phase::Bottom { top, into, .. } => {
                    if moved < by {
                        return follow();
                    }
                    return Outcome::Ready(draw.seated(Position::Pinned {
                        top,
                        into,
                        wipes,
                        revealed: false,
                    }));
                }
            },
        }
    }
}
