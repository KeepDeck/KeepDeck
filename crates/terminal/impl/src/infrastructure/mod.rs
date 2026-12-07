//! What the terminal needs from the world: the GPU painter that draws a
//! [`crate::domain::frame::Frame`] ([`paint`], wgpu only), the render loop
//! that draws each shown pane when its Frame changes (`render_loop`, wgpu
//! only), the terminals — each a feeder thread that reads its program's
//! output into its screen and hands its Frames out ([`terminals`]) — the
//! surface that routes the terminals' Frames to the views the page shows
//! them in ([`surface`], no platform), the thread that packs the histories'
//! closed blocks ([`packer`]) and, on macOS, where its face is and the
//! display its panes are shown in ([`macos`]), behind the domain's port
//! ([`crate::domain::display`]). No rule lives
//! here: the painter draws what a Frame says, the render loop draws what
//! changed whenever the display ticks, a feeder carries out what its
//! terminal's machine ([`crate::domain::terminal`]) decides, the surface
//! sends each Frame where the page's layout says, the packer packs what a
//! history hands out, and the display places what the epochs' machine of
//! the domain ([`crate::domain::epochs`]) decides.

pub mod macos;
pub mod packer;
pub mod paint;
pub(crate) mod render_loop;
pub mod surface;
pub mod terminals;
