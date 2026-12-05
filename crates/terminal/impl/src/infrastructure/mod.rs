//! What the terminal needs from the world: the GPU painter that draws a
//! [`crate::domain::frame::Frame`] ([`paint`], wgpu only), the render loop
//! that draws each shown pane when its Frame changes (`render_loop`, wgpu
//! only) and, on macOS, where its face is and the display its panes are shown
//! in ([`macos`]). No product rule lives here: the painter draws what a Frame
//! says, and the display's own rules are mechanism — when to draw, when a
//! layer moves with the page.

pub mod macos;
pub mod paint;
pub(crate) mod render_loop;
