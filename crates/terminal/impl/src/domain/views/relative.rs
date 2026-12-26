//! Seat a view by walking from its anchor, without preparing history counts.

use keepdeck_vt::{Need, RenderView, RowId, Seek, SeekFrom, SeekResult};

use super::{row_shift, Draw, Position, Seated, SCROLL_BOTTOM_EPSILON};
use crate::domain::frame::TextPoint;

/// The last row when the person started moving away from Follow. Its
/// identity survives a delayed draw and a restart at another width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tail {
    position: RowId,
    pub(super) wipes: u64,
}

impl Tail {
    pub(crate) fn at(screen: &RenderView<'_>, wipes: u64) -> Option<Self> {
        match screen.step(SeekFrom::Last, 0) {
            SeekResult::Reached { position, .. } => Some(Self { position, wipes }),
            _ => None,
        }
    }

    /// Whether a view `owed` points below where this was its last row comes to
    /// the newest one. Not told, and so no, when a record is missing for that.
    pub(super) fn meets_bottom(
        self,
        screen: &RenderView<'_>,
        owed: f64,
        row_pt: Option<f64>,
    ) -> bool {
        let below = row_shift(0.0, owed, row_pt).0.saturating_add(1);
        match screen.step(SeekFrom::Row(self.position), below) {
            SeekResult::Reached { moved, .. } => moved < below,
            SeekResult::Empty => true,
            SeekResult::Need { .. } | SeekResult::Lost => false,
        }
    }
}

/// What a pass over the rows came to: the seat, or the record missing to go
/// on with, from `progress`.
pub(crate) enum Walked<P> {
    Ready(Seated),
    Need { need: Need, progress: Box<P> },
}

/// Keep the original move separate from the distance left in a suspended
/// step. Losing that step restarts the move, even during the bottom check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    movement: Movement,
    phase: Phase,
    resume: Option<Seek>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Movement {
    from: SeekFrom,
    /// The cell the view stands by, which tells its row at the width walked
    /// at in place of `from`.
    anchor: Option<TextPoint>,
    /// The row that holds it, once found.
    row: Option<RowId>,
    wipes: u64,
    /// The points it is counted from: it starts over with them.
    owed: f64,
    by: i64,
    into: f64,
    /// Whether it stays where its search put it: lost with its line.
    revealed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Move,
    /// A later turn extended the move past a previously reached candidate.
    From { top: RowId, moved: i64 },
    Bottom { top: RowId, moved: i64 },
}

impl Movement {
    fn start(draw: &Draw, owed: f64, from: SeekFrom, into: f64, wipes: u64) -> Option<Self> {
        let movement = Self::of(draw, owed, from, into, wipes);
        if from != SeekFrom::Last {
            return Some(movement);
        }
        (movement.by < 0).then(|| movement.raised(draw))
    }

    /// The same, `from` the last row a view shows and not its top.
    fn raised(mut self, draw: &Draw) -> Self {
        let rows = i64::from(draw.rows.saturating_sub(1));
        self.by = self.by.saturating_sub(rows);
        self
    }

    fn of(draw: &Draw, owed: f64, from: SeekFrom, into: f64, wipes: u64) -> Self {
        let row_pt = draw.metrics.and_then(|metrics| metrics.row_pt());
        let (by, into) = row_shift(into, owed, row_pt);
        Self {
            from,
            anchor: None,
            row: None,
            wipes,
            owed,
            by,
            into,
            revealed: false,
        }
    }

    fn for_draw(draw: &Draw, wipes: u64, tail: Option<Tail>) -> Option<Self> {
        match draw.position {
            Position::Follow => {
                let Some(tail) = tail else {
                    return Self::start(draw, draw.by, SeekFrom::Last, 0.0, wipes);
                };
                // It may owe a way down too: to rows printed since.
                let from = SeekFrom::Row(tail.position);
                Some(Self::of(draw, draw.by, from, 0.0, tail.wipes).raised(draw))
            }
            Position::Pinned {
                top, into, wipes, ..
            } => {
                let mut movement = Self::start(draw, draw.by, SeekFrom::Row(top), into, wipes)?;
                movement.anchor = draw.position.anchor();
                movement.revealed = draw.stays_revealed();
                Some(movement)
            }
        }
    }

    /// Where it starts at the width walked at: the row its anchor stands on,
    /// found once; none when that line is not held.
    fn origin(&mut self, screen: &RenderView<'_>) -> Result<Option<SeekFrom>, Need> {
        let Some(point) = self.anchor else {
            return Ok(Some(self.from));
        };
        if self.row.is_none() {
            let holding = screen.row_holding(point.line, point.col)?;
            self.row = holding.map(|row| row.id);
        }
        Ok(self.row.map(SeekFrom::Row))
    }

    /// The cell the view stands by on: the one it stood by, when it was not
    /// moved from there.
    fn cell(self, moved: i64) -> Option<u32> {
        self.anchor
            .filter(|_| self.owed == 0.0 && moved == 0)
            .map(|point| point.col)
    }

    /// Only a move past the first row loses its fractional offset.
    fn offset(self, moved: i64) -> f64 {
        if moved > self.by {
            0.0
        } else {
            self.into
        }
    }

    /// Where `draw`'s view stands at row `top`, `moved` rows from its start.
    fn seated(self, draw: &Draw, top: RowId, moved: i64, wipes: u64) -> Seated {
        draw.seated(Position::Pinned {
            top,
            cell: self.cell(moved),
            into: self.offset(moved),
            wipes,
            revealed: self.revealed,
        })
    }

    fn probe(self, moved: i64, draw: &Draw) -> i64 {
        let row_pt = draw.metrics.and_then(|metrics| metrics.row_pt());
        let extra = row_pt.map_or(0, |height| {
            ((self.offset(moved) + SCROLL_BOTTOM_EPSILON) / height).floor() as i64
        });
        i64::from(draw.rows).max(1).saturating_add(extra)
    }
}

impl Progress {
    /// Nothing walked yet of what `draw` owes; none when it follows for it.
    fn start(draw: &Draw, wipes: u64, tail: Option<Tail>, at_hand: Option<RowId>) -> Option<Self> {
        let mut movement = Movement::for_draw(draw, wipes, tail)?;
        movement.row = at_hand;
        Some(Self {
            movement,
            phase: Phase::Move,
            resume: None,
        })
    }

    /// Nothing walked yet of a view that stands at the top of `from`
    /// itself, whatever it owes.
    pub(super) fn landing(from: SeekFrom, wipes: u64) -> Self {
        Self {
            movement: Movement {
                from,
                anchor: None,
                row: None,
                wipes,
                owed: 0.0,
                by: 0,
                into: 0.0,
                revealed: false,
            },
            phase: Phase::Move,
            resume: None,
        }
    }

    /// The caller has matched the wheel gesture, target and screen. Keep a
    /// seek only if it still visits the same record on the same leg.
    pub(super) fn retarget(mut self, draw: &Draw, tail: Option<Tail>) -> Option<Self> {
        let old = self.movement;
        let mut movement = Movement::for_draw(draw, old.wipes, tail)?;
        let crossed = self.phase.crossed();
        if movement.from != old.from
            || movement.anchor != old.anchor
            || movement.wipes != old.wipes
            || movement.by.is_negative() != old.by.is_negative()
            || movement.by.unsigned_abs() < crossed.unsigned_abs()
        {
            return None;
        }
        match self.phase {
            Phase::Bottom { moved, .. } if movement.by == old.by || movement.by == moved => {
                // A shorter probe may end before the suspended cursor.
                // In that case restart just the probe at this candidate.
                self.resume = self
                    .resume
                    .and_then(|seek| seek.retarget(movement.probe(moved, draw)));
            }
            Phase::Bottom { top, moved } => {
                self.phase = Phase::From { top, moved };
                self.resume = None;
            }
            Phase::Move | Phase::From { .. } => {
                if let Some(seek) = self.resume {
                    self.resume = Some(seek.retarget(movement.by - crossed)?);
                }
            }
        }
        movement.row = old.row;
        self.movement = movement;
        Some(self)
    }

    pub(super) fn awaits_record(self) -> bool {
        let Movement { anchor, row, .. } = self.movement;
        self.resume.is_some() || (anchor.is_some() && row.is_none())
    }
}

impl Phase {
    fn crossed(self) -> i64 {
        match self {
            Self::Move => 0,
            Self::From { moved, .. } | Self::Bottom { moved, .. } => moved,
        }
    }
}

/// Start or continue the same draw at the same width. Only the eventual
/// `Seated` accounts for the points owed by the view. `at_hand` is the row
/// the view's anchor stands on at this width, when the frame on screen tells
/// it.
pub(crate) fn seat(
    screen: &RenderView<'_>,
    draw: &Draw,
    wipes: u64,
    tail: Option<Tail>,
    progress: Option<Progress>,
    at_hand: Option<RowId>,
) -> Walked<Progress> {
    match progress.or_else(|| Progress::start(draw, wipes, tail, at_hand)) {
        Some(progress) => walk(screen, draw, wipes, progress, End::Bottom),
        None => Walked::Ready(draw.seated(Position::Follow)),
    }
}

/// Where what the view owes takes it, as [`seat`], for a caller that knows
/// the bottom's top: the rows below are not looked at, and the top may be
/// lower than that. A view that owes nothing reads nothing when its row is
/// `at_hand`.
pub(super) fn stand(
    screen: &RenderView<'_>,
    draw: &Draw,
    wipes: u64,
    tail: Option<Tail>,
    progress: Option<Progress>,
    at_hand: Option<RowId>,
) -> Walked<Progress> {
    let Some(progress) = progress.or_else(|| Progress::start(draw, wipes, tail, at_hand)) else {
        return Walked::Ready(draw.seated(Position::Follow));
    };
    let Progress {
        movement, phase, ..
    } = progress;
    match movement.row.filter(|row| row.line >= screen.first()) {
        Some(top) if movement.by == 0 && phase == Phase::Move => {
            Walked::Ready(movement.seated(draw, top, 0, wipes))
        }
        _ => walk(screen, draw, wipes, progress, End::Top),
    }
}

/// Stand the view at the top of row `from` itself, spending none of what
/// `draw` owes: at the bottom, or with no more rows than it shows, it
/// follows; at the oldest row held when `from` left. `progress` goes on
/// only if it is of the same row.
pub(super) fn land(
    screen: &RenderView<'_>,
    draw: &Draw,
    wipes: u64,
    from: SeekFrom,
    progress: Option<Progress>,
) -> Walked<Progress> {
    let landing = Progress::landing(from, wipes);
    let progress = progress
        .filter(|progress| progress.movement == landing.movement)
        .unwrap_or(landing);
    walk(screen, draw, wipes, progress, End::Bottom)
}

/// What a walk looks for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// The row the view moves to.
    Top,
    /// Whether it follows from there too: fewer rows are below than it shows.
    Bottom,
}

fn walk(
    screen: &RenderView<'_>,
    draw: &Draw,
    wipes: u64,
    progress: Progress,
    end: End,
) -> Walked<Progress> {
    let follow = || Walked::Ready(draw.seated(Position::Follow));
    let Progress {
        mut movement,
        mut phase,
        mut resume,
    } = progress;

    loop {
        let (from, by) = match phase {
            Phase::Move => match movement.origin(screen) {
                Ok(from) => (from, movement.by),
                Err(need) => {
                    return Walked::Need {
                        need,
                        progress: Box::new(Progress {
                            movement,
                            phase,
                            resume: None,
                        }),
                    };
                }
            },
            Phase::From { top, moved } => (Some(SeekFrom::Row(top)), movement.by - moved),
            Phase::Bottom { top, moved } => {
                (Some(SeekFrom::Row(top)), movement.probe(moved, draw))
            }
        };
        let step = if let Some(seek) = resume.take() {
            // A newer continuation can survive eviction of the candidate.
            if matches!(phase, Phase::Bottom { top, .. } | Phase::From { top, .. }
                if top.line < screen.first())
            {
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
            from.map_or(SeekResult::Lost, |from| screen.step(from, by))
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
                return Walked::Need {
                    need,
                    progress: Box::new(Progress {
                        movement,
                        phase,
                        resume: Some(resume),
                    }),
                };
            }
            SeekResult::Empty => return follow(),
            SeekResult::Lost if !matches!(phase, Phase::Move) => {
                phase = Phase::Move;
            }
            SeekResult::Lost => {
                // The original line itself is gone. Start the entire scroll
                // at the new bottom after a wipe, or at the oldest held row.
                let from = if wipes > movement.wipes {
                    SeekFrom::Last
                } else {
                    SeekFrom::First
                };
                let Some(restarted) = Movement::start(draw, movement.owed, from, 0.0, wipes)
                else {
                    return follow();
                };
                movement = restarted;
                phase = Phase::Move;
            }
            SeekResult::Reached {
                position, moved, ..
            } => match phase {
                Phase::Move | Phase::From { .. } => {
                    let moved = phase.crossed() + moved;
                    if end == End::Top {
                        return Walked::Ready(movement.seated(draw, position, moved, wipes));
                    }
                    phase = Phase::Bottom {
                        top: position,
                        moved,
                    };
                }
                Phase::Bottom { top, moved: crossed } => {
                    if moved < by {
                        return follow();
                    }
                    return Walked::Ready(movement.seated(draw, top, crossed, wipes));
                }
            },
        }
    }
}
