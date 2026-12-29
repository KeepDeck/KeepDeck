use super::*;
use crate::domain::PreviewKind;
use keepdeck_lifecycle_api::{LiveDirectory, LiveWorkspace, TeamId, WorkspaceId};
use std::fs;
use std::os::unix::fs::symlink;

fn attachment(path: &Path, generation: u64) -> LiveDirectory {
    LiveDirectory {
        cwd: path.to_str().unwrap().into(),
        generation,
        assigned_at: 1,
    }
}
fn roots(root: &Path) -> LiveRoots {
    let ws = LiveWorkspace {
        instance: "attempt".into(),
        directory: attachment(root, 1),
        teams: BTreeMap::new(),
    };
    LiveRoots(Arc::new(BTreeMap::from([(
        WorkspaceId("workspace".into()),
        Arc::new(ws),
    )])))
}
fn ws(roots: &mut LiveRoots) -> &mut LiveWorkspace {
    Arc::make_mut(Arc::make_mut(&mut roots.0).values_mut().next().unwrap())
}
fn request(service: &Arc<Previews>, path: &Path) -> Request {
    service
        .begin("read".into(), path.to_str().unwrap().into())
        .unwrap()
}
fn service(root: &Path) -> Arc<Previews> {
    let roots = roots(root);
    Arc::new(Previews::new(move || roots.clone()))
}

#[test]
fn nearest_unique_owner_including_shared_team_directories() {
    let mut live = roots(Path::new("/work"));
    let teams = &mut ws(&mut live).teams;
    teams.insert(TeamId("shared".into()), attachment(Path::new("/work"), 2));
    teams.insert(
        TeamId("other".into()),
        attachment(Path::new("/work/site"), 3),
    );
    assert_eq!(
        domain::select(&live, "/work/site/a")
            .unwrap()
            .directory
            .generation,
        3
    );
    assert_eq!(
        domain::select(&live, "/work/sites/a")
            .unwrap()
            .directory
            .generation,
        1
    );
    assert_eq!(domain::select(&live, "/workspace/a"), Err(Error::Denied));
    ws(&mut live).teams.insert(
        TeamId("duplicate".into()),
        attachment(Path::new("/work/site"), 4),
    );
    assert_eq!(domain::select(&live, "/work/site/a"), Err(Error::Denied));
}

#[test]
fn owner_and_file_must_still_match_when_publishing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, "same").unwrap();
    let current = Arc::new(Mutex::new(roots(dir.path())));
    let latest = current.clone();
    let service = Arc::new(Previews::new(move || latest.lock().unwrap().clone()));
    let first = request(&service, &path).open().unwrap();
    let reading = request(&service, &path);
    let result = reading.read(|_, _, _| {
        ws(&mut current.lock().unwrap()).directory.generation += 1;
        Ok(())
    });
    drop(reading);
    assert_eq!(result, Err(Error::Denied));
    assert_ne!(
        first.version,
        request(&service, &path).open().unwrap().version
    );
    let queued = request(&service, &path);
    ws(&mut current.lock().unwrap()).instance = "next".into();
    assert_eq!(queued.open().unwrap_err(), Error::Denied);
    let result = request(&service, &path).read(|_, _, _| {
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::write(&path, "same").unwrap();
        Ok(())
    });
    assert_eq!(result, Err(Error::Changed));
}

#[test]
fn no_link_or_parent_walk_and_no_late_answer_after_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, "plain").unwrap();
    let service = service(dir.path());
    symlink(&path, dir.path().join("link")).unwrap();
    symlink(dir.path(), dir.path().join("via")).unwrap();
    for file in ["link", "via/file"] {
        assert!(request(&service, &dir.path().join(file)).open().is_err());
    }
    assert!(service
        .begin(
            "id".into(),
            dir.path().join("../other").to_string_lossy().into()
        )
        .is_err());
    let result = request(&service, &path).read(|_, _, _| {
        service.cancel("read");
        Ok(())
    });
    assert_eq!(result, Err(Error::Cancelled));
    assert_eq!(
        request(&service, &path)
            .open()
            .unwrap()
            .file
            .text
            .as_deref(),
        Some("plain")
    );
}

#[test]
fn content_selects_the_kind_and_preserves_a_split_character_as_truncated_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.png");
    let service = service(dir.path());
    let mut data = " ".repeat(TEXT_LIMIT as usize - 1);
    data.push('Я');
    fs::write(&path, data).unwrap();
    let opened = request(&service, &path).open().unwrap();
    assert_eq!(opened.kind, PreviewKind::Text);
    assert!(opened.file.truncated);
    assert_eq!(opened.file.read_bytes, TEXT_LIMIT - 1);
    assert_eq!(opened.file.text.unwrap().len() as u64, TEXT_LIMIT - 1);
    for (bytes, kind) in [
        (b"GIF89a".as_slice(), PreviewKind::Image),
        (b"%PDF-", PreviewKind::Pdf),
        (b"\x00", PreviewKind::Binary),
    ] {
        fs::write(&path, bytes).unwrap();
        let reply = request(&service, &path).open().unwrap();
        assert_eq!(reply.kind, kind);
        assert!(reply.file.is_binary && reply.file.text.is_none());
    }
}

#[test]
fn rendering_needs_the_original_owner_file_and_verified_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.txt");
    let current = Arc::new(Mutex::new(roots(dir.path())));
    let latest = current.clone();
    let service = Arc::new(Previews::new(move || latest.lock().unwrap().clone()));
    image::DynamicImage::new_rgb8(5, 3)
        .save_with_format(&path, image::ImageFormat::Png)
        .unwrap();
    let original = request(&service, &path).open().unwrap();
    assert_eq!(original.kind, PreviewKind::Image);
    let render = || request(&service, &path).render(&original.version, PreviewMode::Image);
    assert!(matches!(
        render(),
        Ok(PreviewRender::Image {
            width: 5,
            height: 3,
            ..
        })
    ));
    ws(&mut current.lock().unwrap()).directory.generation += 1;
    assert_eq!(render().unwrap_err(), Error::Changed);
    let version = request(&service, &path).open().unwrap().version;
    fs::write(&path, b"GIF89a").unwrap();
    assert_eq!(
        request(&service, &path)
            .render(&version, PreviewMode::Image)
            .unwrap_err(),
        Error::Changed
    );
    let broken = request(&service, &path).open().unwrap();
    assert_eq!(
        request(&service, &path)
            .render(&broken.version, PreviewMode::Image)
            .unwrap_err(),
        Error::Invalid
    );
}
