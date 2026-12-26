//! The app's system banners: what telling the person by one takes as
//! `domain`, pure, and as `infrastructure`, macOS's notification center —
//! asked for the permission, handed the banner, and heard when one is opened.

pub mod domain;
#[cfg(target_os = "macos")]
pub mod infrastructure;
