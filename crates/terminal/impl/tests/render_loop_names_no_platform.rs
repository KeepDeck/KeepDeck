//! The render loop knows wgpu and Frames, no platform: whatever runs it
//! gives it its inputs and carries out its outputs. Read as
//! `keepdeck-purity` reads one file, it names no Objective-C framework of
//! the crate's, nothing of the macOS infrastructure, no thread and no clock.

use std::path::Path;

/// The crate's dependencies that speak to the platform.
const PLATFORM: &[&str] = &[
    "block2",
    "objc2",
    "objc2_app_kit",
    "objc2_core_foundation",
    "objc2_core_graphics",
    "objc2_core_image",
    "objc2_core_video",
    "objc2_foundation",
    "objc2_metal",
    "objc2_quartz_core",
];

#[test]
fn the_render_loop_names_no_platform_no_thread_and_no_clock() {
    let refused: Vec<&str> = PLATFORM
        .iter()
        .copied()
        .chain(["crate::infrastructure::macos", "std::thread", "std::time"])
        .collect();
    let render_loop = keepdeck_purity::read_file(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        "src/infrastructure/render_loop.rs",
        &refused,
    );
    let unlisted: Vec<&String> = render_loop
        .dependencies
        .iter()
        .filter(|name| name.starts_with("objc2") || name.starts_with("block2"))
        .filter(|name| !PLATFORM.contains(&name.as_str()))
        .collect();
    assert!(
        unlisted.is_empty(),
        "a platform dependency the test does not refuse: {unlisted:?}"
    );
    assert!(
        render_loop.breaches.is_empty(),
        "the render loop names the platform:\n{}",
        render_loop.breaches.join("\n")
    );
}
