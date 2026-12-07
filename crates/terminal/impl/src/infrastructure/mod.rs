//! What the terminal needs from the world: the GPU painter that draws a
//! [`crate::domain::frame::Frame`] ([`paint`], wgpu only), the render loop
//! that draws each shown pane when its Frame changes (`render_loop`, wgpu
//! only), the terminals — each a feeder thread that reads its program's
//! output into its screen and hands its Frames out ([`terminals`]) — the
//! thread that packs the histories' closed blocks ([`packer`]), the timers a
//! machine run off the runtime owes (`timers`) and, on macOS, where its face
//! is and the display its panes are shown in ([`macos`]). No rule lives
//! here: the painter draws what a Frame says, the render loop draws what
//! changed whenever the display ticks, a feeder carries out what its
//! terminal's machine ([`crate::domain::terminal`]) decides, the packer packs
//! what a history hands out, and the display places what the epochs' machine
//! of the domain ([`crate::domain::epochs`]) decides.

pub mod macos;
pub mod packer;
pub mod paint;
pub(crate) mod render_loop;
pub mod terminals;
pub(crate) mod timers;
