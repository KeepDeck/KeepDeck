//! The feeder's side of the link under a pointer that holds nothing: read on
//! the screen a step at a time, and what it came to told to the views, which
//! say what is asked for next ([`crate::domain::views::over`]). A reading that
//! waits for a record is kept here under the request it waits for.

use std::collections::VecDeque;

use super::{seating, Feeder, Step};
use crate::domain::frame::TextPoint;
use crate::domain::layout::ViewId;
use crate::domain::links::Found;
use crate::domain::pointer::{Hit, Place, Pointer};
use crate::domain::reads::{self, RequestId, Source};
use crate::domain::under::{LinkRead, Untold};
use crate::domain::views::{self, over::Came};

/// A reading that waits for a record.
pub(super) struct Parked {
    request: RequestId,
    cell: TextPoint,
    read: LinkRead,
}

/// Why what lies under a pointer is asked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    /// It moved, over the frame on screen: a cell read already is known.
    Moved,
    /// The view was drawn anew under it: all is read in the frame last shown.
    Still,
}

/// What a step of a reading gave.
struct Told {
    link: Option<Found>,
    /// None when the views know where the reading stands.
    came: Option<Came>,
    /// The reading, when it is to go on.
    read: Option<(TextPoint, LinkRead)>,
}

impl Told {
    /// The views know the `link`, or that none is taken.
    fn known(link: Option<Found>) -> Told {
        Told {
            link,
            came: None,
            read: None,
        }
    }

    fn untold() -> Told {
        Told {
            link: None,
            came: Some(Came::Untold),
            read: None,
        }
    }
}

impl Feeder {
    /// `pointer`, which holds nothing over `view`, told to the views with the
    /// link under it; nothing for a fallen screen.
    pub(super) fn hover(
        &mut self,
        view: ViewId,
        pointer: Pointer,
        asked: Asked,
        queue: &mut VecDeque<Step>,
    ) {
        let Some(tracking) = self.tracking() else {
            return;
        };
        let told = if views::takes_link(&self.views, view, pointer, tracking) {
            self.seek(view, pointer, asked)
        } else {
            Told::known(None)
        };
        self.tell_over(view, pointer, tracking, asked, told, queue);
    }

    /// The reading that waited for `request`, gone on with now that its
    /// record is loaded.
    pub(super) fn go_on(
        &mut self,
        view: ViewId,
        request: RequestId,
        pointer: Pointer,
        queue: &mut VecDeque<Step>,
    ) {
        let parked = self.texts.remove(&view);
        let (Some(Parked { cell, read, .. }), Some(tracking)) = (
            parked.filter(|parked| parked.request == request),
            self.tracking(),
        ) else {
            return;
        };
        let told = self.read_on(cell, read);
        self.tell_over(view, pointer, tracking, Asked::Still, told, queue);
    }

    /// Every reading of `view`'s text let go, its selection's too, and the
    /// `request` one waited for withdrawn.
    pub(super) fn drop_text(
        &mut self,
        view: ViewId,
        request: Option<RequestId>,
        queue: &mut VecDeque<Step>,
    ) {
        self.texts.remove(&view);
        self.takings.retain(|&(of, _), _| of != view);
        if let Some(request) = request {
            let source = Source::Text(view);
            self.queue_read(reads::Event::Cancel { source, request }, queue);
        }
    }

    /// The link under `pointer` over `view`'s text, read anew unless the
    /// pointer only moved and its cell is known.
    fn seek(&mut self, view: ViewId, pointer: Pointer, asked: Asked) -> Told {
        let drawn = match asked {
            Asked::Moved => self.on_screen(view),
            Asked::Still => self.just_shown(view),
        };
        let Some(drawn) = drawn else {
            return Told::untold();
        };
        let Some((place, cell)) =
            Place::of(&drawn, pointer.at).and_then(|place| Some((place, place.cell?)))
        else {
            return Told::untold();
        };
        if asked == Asked::Moved {
            if let Some(link) = self.views.known(view, cell) {
                return Told::known(link);
            }
        }
        if !self.tells(view, &drawn) {
            return Told::untold();
        }
        self.read_on(cell, LinkRead::over(&drawn, &place, self.references))
    }

    /// The next step of `read`, the link's on `cell`, on the screen as it is
    /// now. One that cannot be told of the frame it was asked on is over: the
    /// view is drawn anew for what changed, or once the frame is closed.
    fn read_on(&mut self, cell: TextPoint, mut read: LinkRead) -> Told {
        let Some(screen) = &mut self.screen else {
            return Told::untold();
        };
        self.views.observe(seating::facts(screen));
        match read.step(screen, self.views.moment()) {
            Ok(told) => Told {
                link: told.map(|told| told.found),
                came: Some(Came::Told(cell)),
                read: None,
            },
            Err(Untold::Need(need)) => Told {
                link: None,
                came: Some(Came::Missing {
                    cell,
                    reserve: need.reserve,
                }),
                read: Some((cell, read)),
            },
            Err(Untold::Open | Untold::Changed | Untold::Lost) => Told::untold(),
        }
    }

    /// `told` told to the views: the pointer with the link first, then where
    /// the reading stands. It is kept if they wait for its record.
    fn tell_over(
        &mut self,
        view: ViewId,
        pointer: Pointer,
        tracking: bool,
        asked: Asked,
        told: Told,
        queue: &mut VecDeque<Step>,
    ) {
        let Told { link, came, read } = told;
        let hit = Box::new(Hit { text: None, link });
        let event = match asked {
            Asked::Moved => views::Event::Pointer {
                view,
                pointer,
                hit,
                tracking,
                thumb: false,
                seen: None,
            },
            Asked::Still => views::Event::Under {
                view,
                pointer,
                hit,
                tracking,
            },
        };
        self.step_views(event, queue);
        let Some(came) = came else {
            return;
        };
        self.step_views(
            views::Event::Sought {
                view,
                pointer,
                came,
            },
            queue,
        );
        if let Some((cell, read)) = read {
            if let Some(request) = self.views.awaited(view, cell) {
                self.texts.insert(
                    view,
                    Parked {
                        request,
                        cell,
                        read,
                    },
                );
            }
        }
    }
}
