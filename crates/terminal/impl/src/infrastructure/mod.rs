//! What the terminal needs from the world: the GPU painter that draws a
//! [`crate::domain::frame::Frame`] ([`paint`], wgpu only) and, on macOS, where
//! its face is ([`macos`]). No rule lives here: the painter draws what a Frame
//! says.

pub mod macos;
pub mod paint;
