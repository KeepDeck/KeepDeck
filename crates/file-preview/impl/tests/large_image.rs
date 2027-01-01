use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageFormat, RgbaImage};
use keepdeck_file_preview::{
    domain::{PreviewKind, PreviewMode, PreviewRender, IMAGE_LIMIT, TEXT_LIMIT},
    infrastructure::Previews,
};
use keepdeck_lifecycle_api::{LiveDirectory, LiveRoots, LiveWorkspace, WorkspaceId};
use std::collections::BTreeMap;
use std::sync::Arc;

#[test]
fn image_render_reads_the_pixels_past_the_text_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("document.dat");
    // Incompressible rows put actual pixels beyond the initial read.
    let mut state = 123456_u32;
    let input = RgbaImage::from_fn(640, 512, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        image::Rgba(state.to_le_bytes())
    });
    input.save_with_format(&path, ImageFormat::Png).unwrap();
    let bytes = path.metadata().unwrap().len();
    assert!(bytes > TEXT_LIMIT && bytes < IMAGE_LIMIT);
    let workspace = LiveWorkspace {
        instance: "test".into(),
        assigned_at: 1,
        generation: 1,
        folders: BTreeMap::from([("root".into(), LiveDirectory {
            cwd: root.to_str().unwrap().into(),
            generation: 1,
            assigned_at: 1,
        })]),
        teams: BTreeMap::new(),
        git_folders: BTreeMap::new(),
        unproven: Default::default(),
        starts: BTreeMap::new(),
    };
    let roots = LiveRoots(Arc::new(BTreeMap::from([(
        WorkspaceId("workspace".into()),
        Arc::new(workspace),
    )])));
    let service = Arc::new(Previews::new(|_| false, move || roots.clone()));
    let request = || {
        service
            .begin("image".into(), path.to_str().unwrap().into())
            .unwrap()
    };
    let opened = request().open().unwrap();
    assert_eq!(opened.kind, PreviewKind::Image);
    assert!(opened.file.truncated);
    let PreviewRender::Image { src, .. } = request()
        .render(&opened.version, PreviewMode::Image)
        .unwrap()
    else {
        panic!("expected an image")
    };
    let bytes = STANDARD
        .decode(src.strip_prefix("data:image/png;base64,").unwrap())
        .unwrap();
    let actual = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!(actual.dimensions(), input.dimensions());
    assert!(actual.as_raw() == input.as_raw());
}
