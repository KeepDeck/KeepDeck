//! What the terminal needs from the world: the GPU painter that draws a
//! [`crate::domain::frame::Frame`] ([`paint`], wgpu only), the render loop
//! that draws each shown pane when its Frame changes (`render_loop`, wgpu
//! only), the terminals — each a feeder thread that reads its program's
//! output into its screen and shows its Frames in the views that show it
//! ([`terminals`]) — the
//! thread that packs the histories' closed blocks ([`packer`]) and, on
//! macOS, where its face is and the display its panes are shown in
//! ([`macos`]), behind the domain's port ([`crate::domain::display`]). No
//! rule lives here: the painter draws what a Frame says, the render loop
//! draws what changed whenever the display ticks, a feeder carries out what
//! its terminal's machine ([`crate::domain::terminal`]) and its views'
//! ([`crate::domain::views`]) decide, the packer
//! packs what a history hands out, and the display places what the epochs'
//! machine of the domain ([`crate::domain::epochs`]) decides.

use std::time::Duration;

#[cfg(feature = "bench-window")]
pub(crate) mod bench_clock;
#[cfg(feature = "bench-window")]
pub mod heap_facts;
pub mod macos;
pub mod packer;
pub mod paint;
pub(crate) mod render_loop;
#[allow(dead_code)]
pub(crate) mod spill_file;
pub use spill_file::{is_block_file_name, is_session_dir_name, Usage};
#[cfg(feature = "bench-window")]
pub use spill_file::trial::Trial;
pub mod terminals;

/// Now, on the clock the window's events are timed by: the system's uptime
/// on macOS; elsewhere, until a platform brings its own events, the time
/// since this was first read.
pub(crate) fn now() -> Duration {
    #[cfg(target_os = "macos")]
    {
        macos::now()
    }
    #[cfg(not(target_os = "macos"))]
    {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed()
    }
}
