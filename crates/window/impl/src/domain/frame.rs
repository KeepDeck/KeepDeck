//! The window's frame, in logical points — the coordinates a [`Rect`], a
//! [`Point`] and a [`Screen`] share — and the two rules on it: where a
//! window is built from the frame kept, and what is kept of a window once it
//! is quiet.

use serde::Serialize;
use ts_rs::TS;

/// A point, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A size, in logical points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[ts(export, export_to = "window/")]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// A window's frame: the top left corner of its outer frame and the size of
/// its content — what a window is built at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// The two share an area: rects that only touch share none.
    fn overlaps(&self, other: &Rect) -> bool {
        let width = (self.x + self.width).min(other.x + other.width) - self.x.max(other.x);
        let height = (self.y + self.height).min(other.y + other.height) - self.y.max(other.y);
        width > 0.0 && height > 0.0
    }
}

/// What is kept of the window: one frame for every launch, and whether the
/// window was in full screen. The default keeps no frame and no full screen:
/// the window KeepDeck opened before it kept one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub rect: Option<Rect>,
    pub fullscreen: bool,
}

/// The window as it was read: where its outer frame stands, the size of its
/// web view — which fills its content, so it is the content's size too — the
/// part of it the page is laid out in, and whether it is in full screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub at: Point,
    pub view: Size,
    /// The part of the web view its page is laid out in: the view less the
    /// title bar the view runs under, which the page's viewport leaves out.
    /// The window is built and kept at its `view`; the page stands in this.
    pub page: Size,
    pub fullscreen: bool,
}

/// How a window is built: where, unless the system picks; its size; and the
/// least it may be made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub at: Option<Point>,
    pub size: Size,
    pub min: Size,
}

/// A screen connected: its frame, in the coordinates of a window's, and
/// whether it is the main one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub frame: Rect,
    pub main: bool,
}

/// The least a window is made.
pub const MIN_FRAME: Size = Size {
    width: 800.0,
    height: 500.0,
};

/// The size of a window with no frame kept, or none it can be built in.
pub const DEFAULT_SIZE: Size = Size {
    width: 1280.0,
    height: 800.0,
};

impl Frame {
    /// Where a window is built from this frame, with `screens` the screens
    /// connected:
    /// - no frame kept → where the system puts it, at [`DEFAULT_SIZE`];
    /// - a frame that shares an area with a screen, or no screen known to
    ///   judge it by → as kept;
    /// - a frame off every screen → [`DEFAULT_SIZE`] in the middle of the
    ///   main screen, or of the first when none is main: a window is never
    ///   opened out of sight.
    ///
    /// Never smaller than [`MIN_FRAME`]: a frame kept smaller — a file
    /// edited by hand — is built at the least, from its own corner. The
    /// full-screen flag does not move the window: it is entered once the
    /// window is shown.
    pub fn placement(&self, screens: &[Screen]) -> Placement {
        let Some(rect) = self.rect else {
            return Placement {
                at: None,
                size: DEFAULT_SIZE,
                min: MIN_FRAME,
            };
        };
        let kept = Placement {
            at: Some(Point {
                x: rect.x,
                y: rect.y,
            }),
            size: Size {
                width: rect.width.max(MIN_FRAME.width),
                height: rect.height.max(MIN_FRAME.height),
            },
            min: MIN_FRAME,
        };
        if screens.iter().any(|screen| screen.frame.overlaps(&rect)) {
            return kept;
        }
        let Some(screen) = screens
            .iter()
            .find(|screen| screen.main)
            .or(screens.first())
        else {
            return kept;
        };
        let middle = Point {
            x: screen.frame.x + (screen.frame.width - DEFAULT_SIZE.width) / 2.0,
            y: screen.frame.y + (screen.frame.height - DEFAULT_SIZE.height) / 2.0,
        };
        Placement {
            at: Some(middle),
            size: DEFAULT_SIZE,
            min: MIN_FRAME,
        }
    }

    /// What is kept once the window is quiet, as `seen`: in full screen, only
    /// the flag — the frame stays the one it was kept in before; out of it,
    /// the frame read.
    pub fn after(&self, seen: &Seen) -> Frame {
        if seen.fullscreen {
            return Frame {
                rect: self.rect,
                fullscreen: true,
            };
        }
        let rect = Rect {
            x: seen.at.x,
            y: seen.at.y,
            width: seen.view.width,
            height: seen.view.height,
        };
        Frame {
            rect: Some(rect),
            fullscreen: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: Rect = Rect {
        x: 100.0,
        y: 50.0,
        width: 1000.0,
        height: 700.0,
    };

    fn kept() -> Frame {
        Frame {
            rect: Some(KEPT),
            fullscreen: false,
        }
    }

    fn screen(x: f64, y: f64, width: f64, height: f64, main: bool) -> Screen {
        Screen {
            frame: Rect {
                x,
                y,
                width,
                height,
            },
            main,
        }
    }

    fn as_kept() -> Placement {
        Placement {
            at: Some(Point { x: 100.0, y: 50.0 }),
            size: Size {
                width: 1000.0,
                height: 700.0,
            },
            min: MIN_FRAME,
        }
    }

    #[test]
    fn with_no_frame_kept_the_system_places_the_window_at_the_default_size() {
        let default = Placement {
            at: None,
            size: DEFAULT_SIZE,
            min: MIN_FRAME,
        };
        assert_eq!(Frame::default().placement(&[]), default);
        assert_eq!(
            Frame::default().placement(&[screen(0.0, 0.0, 1512.0, 982.0, true)]),
            default
        );
        assert_eq!(
            DEFAULT_SIZE,
            Size {
                width: 1280.0,
                height: 800.0
            }
        );
        assert_eq!(
            MIN_FRAME,
            Size {
                width: 800.0,
                height: 500.0
            }
        );
    }

    #[test]
    fn a_frame_kept_smaller_than_the_least_is_built_at_the_least_from_its_corner() {
        let laptop = screen(0.0, 0.0, 1512.0, 982.0, true);
        let narrow = Frame {
            rect: Some(Rect {
                width: 600.0,
                ..KEPT
            }),
            fullscreen: false,
        };
        let short = Frame {
            rect: Some(Rect {
                height: 300.0,
                ..KEPT
            }),
            fullscreen: false,
        };
        let at = Some(Point { x: 100.0, y: 50.0 });
        assert_eq!(
            narrow.placement(&[laptop]),
            Placement {
                at,
                size: Size {
                    width: MIN_FRAME.width,
                    height: 700.0
                },
                min: MIN_FRAME,
            }
        );
        assert_eq!(
            short.placement(&[]),
            Placement {
                at,
                size: Size {
                    width: 1000.0,
                    height: MIN_FRAME.height
                },
                min: MIN_FRAME,
            }
        );
    }

    #[test]
    fn a_frame_on_a_screen_even_in_part_is_built_as_kept() {
        let laptop = screen(0.0, 0.0, 1512.0, 982.0, true);
        assert_eq!(kept().placement(&[laptop]), as_kept());
        // Most of it on a screen that is not the main one, left of the main.
        let left = screen(-1920.0, 0.0, 1920.0, 1080.0, false);
        let partly = Frame {
            rect: Some(Rect { x: -1500.0, ..KEPT }),
            fullscreen: false,
        };
        let built = partly.placement(&[laptop, left]);
        assert_eq!(
            built.at,
            Some(Point {
                x: -1500.0,
                y: 50.0
            })
        );
        assert_eq!(
            built.size,
            Size {
                width: 1000.0,
                height: 700.0
            }
        );
        // A corner on the main screen is enough.
        let corner = Frame {
            rect: Some(Rect {
                x: 1500.0,
                y: 970.0,
                ..KEPT
            }),
            fullscreen: false,
        };
        assert_eq!(
            corner.placement(&[laptop]).at,
            Some(Point {
                x: 1500.0,
                y: 970.0
            })
        );
    }

    #[test]
    fn a_frame_off_every_screen_opens_at_the_default_size_in_the_middle_of_the_main_one() {
        let side = screen(-1920.0, 0.0, 1920.0, 1080.0, false);
        let main = screen(0.0, 0.0, 1512.0, 982.0, true);
        // Kept on a monitor no longer connected, right of the laptop.
        let gone = Frame {
            rect: Some(Rect {
                x: 2000.0,
                y: 100.0,
                ..KEPT
            }),
            fullscreen: false,
        };
        let middle = Placement {
            at: Some(Point { x: 116.0, y: 91.0 }),
            size: DEFAULT_SIZE,
            min: MIN_FRAME,
        };
        assert_eq!(gone.placement(&[side, main]), middle);
    }

    #[test]
    fn a_frame_that_only_touches_a_screen_is_off_it() {
        let main = screen(0.0, 0.0, 1512.0, 982.0, true);
        let touching = Frame {
            rect: Some(Rect {
                x: 1512.0,
                y: 0.0,
                ..KEPT
            }),
            fullscreen: false,
        };
        assert_eq!(
            touching.placement(&[main]).size,
            DEFAULT_SIZE,
            "an edge in common is no area"
        );
    }

    #[test]
    fn with_no_main_screen_the_first_one_takes_the_window() {
        let first = screen(0.0, 0.0, 1600.0, 1000.0, false);
        let second = screen(1600.0, 0.0, 1920.0, 1080.0, false);
        let gone = Frame {
            rect: Some(Rect {
                x: 5000.0,
                y: 5000.0,
                ..KEPT
            }),
            fullscreen: false,
        };
        assert_eq!(
            gone.placement(&[first, second]).at,
            Some(Point { x: 160.0, y: 100.0 })
        );
    }

    #[test]
    fn with_no_screen_known_the_frame_is_built_as_kept() {
        let gone = Frame {
            rect: Some(Rect {
                x: 5000.0,
                y: 5000.0,
                ..KEPT
            }),
            fullscreen: true,
        };
        assert_eq!(
            gone.placement(&[]).at,
            Some(Point {
                x: 5000.0,
                y: 5000.0
            })
        );
        assert_eq!(
            gone.placement(&[]).size,
            Size {
                width: 1000.0,
                height: 700.0
            }
        );
    }

    #[test]
    fn full_screen_does_not_move_where_the_window_is_built() {
        let full = Frame {
            fullscreen: true,
            ..kept()
        };
        assert_eq!(
            full.placement(&[screen(0.0, 0.0, 1512.0, 982.0, true)]),
            as_kept()
        );
    }

    #[test]
    fn a_window_quiet_out_of_full_screen_keeps_the_frame_read() {
        let seen = Seen {
            at: Point { x: 10.0, y: 20.0 },
            view: Size {
                width: 900.5,
                height: 600.25,
            },
            page: Size {
                width: 900.5,
                height: 600.25,
            },
            fullscreen: false,
        };
        let rect = Rect {
            x: 10.0,
            y: 20.0,
            width: 900.5,
            height: 600.25,
        };
        assert_eq!(
            kept().after(&seen),
            Frame {
                rect: Some(rect),
                fullscreen: false
            }
        );
        // Out of full screen again: the flag goes, the frame read comes back.
        assert_eq!(
            Frame {
                fullscreen: true,
                ..kept()
            }
            .after(&seen),
            Frame {
                rect: Some(rect),
                fullscreen: false
            }
        );
    }

    #[test]
    fn a_window_quiet_in_full_screen_keeps_only_the_flag() {
        let seen = Seen {
            at: Point { x: 0.0, y: 0.0 },
            view: Size {
                width: 1512.0,
                height: 982.0,
            },
            page: Size {
                width: 1512.0,
                height: 982.0,
            },
            fullscreen: true,
        };
        assert_eq!(
            kept().after(&seen),
            Frame {
                rect: Some(KEPT),
                fullscreen: true
            }
        );
        assert_eq!(
            Frame::default().after(&seen),
            Frame {
                rect: None,
                fullscreen: true
            }
        );
    }
}
