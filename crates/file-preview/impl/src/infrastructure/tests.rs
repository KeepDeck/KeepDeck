use super::*;
use crate::domain::PreviewKind;
use keepdeck_lifecycle_api::{LiveDirectory, LiveProject, TeamId, ProjectId};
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
    let project = LiveProject {
        instance: "attempt".into(),
        assigned_at: 1,
        generation: 1,
        folders: BTreeMap::from([("root".into(), attachment(root, 1))]),
        teams: BTreeMap::new(),
        git_folders: BTreeMap::new(),
        unproven: Default::default(),
        starts: BTreeMap::new(),
    };
    LiveRoots(Arc::new(BTreeMap::from([(
        ProjectId("project".into()),
        Arc::new(project),
    )])))
}
fn project(roots: &mut LiveRoots) -> &mut LiveProject {
    Arc::make_mut(Arc::make_mut(&mut roots.0).values_mut().next().unwrap())
}
fn folder(roots: &mut LiveRoots) -> &mut LiveDirectory {
    project(roots).folders.get_mut("root").unwrap()
}
fn request(service: &Arc<Previews>, path: &Path) -> Request {
    service
        .begin("read".into(), path.to_str().unwrap().into())
        .unwrap()
}
fn service(root: &Path) -> Arc<Previews> {
    let roots = roots(root);
    Arc::new(Previews::new(|_| false, move || roots.clone()))
}

#[test]
fn nearest_unique_owner_including_shared_team_directories() {
    let mut live = roots(Path::new("/work"));
    let teams = &mut project(&mut live).teams;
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
    assert_eq!(domain::select(&live, "/project/a"), Err(Error::Denied));
    project(&mut live).teams.insert(
        TeamId("duplicate".into()),
        attachment(Path::new("/work/site"), 4),
    );
    assert_eq!(domain::select(&live, "/work/site/a"), Err(Error::Denied));
}

#[test]
fn a_panes_own_directory_adds_a_root_only_where_no_folder_or_team_is() {
    let start = |live: &mut LiveRoots, path: &str, generation| {
        let held = attachment(Path::new(path), generation);
        project(live).starts.insert(path.into(), held);
    };
    let owner = |live: &LiveRoots, path: &str| {
        domain::select(live, path).map(|found| (found.start, found.directory.generation))
    };
    let mut live = roots(Path::new("/work"));
    start(&mut live, "/old", 2);
    start(&mut live, "/work", 3);
    start(&mut live, "/work/site", 4);
    assert_eq!(owner(&live, "/old/a"), Ok((true, 2)));
    assert_eq!(owner(&live, "/older/a"), Err(Error::Denied));
    assert_eq!(owner(&live, "/work/a"), Ok((false, 1)));
    assert_eq!(owner(&live, "/work/site/a"), Ok((true, 4)));

    // Another project: a pane in the same directory conflicts, a team in it
    // or its folder keeps it.
    let mut other = roots(Path::new("/other"));
    start(&mut other, "/old", 5);
    let other = project(&mut other).clone();
    Arc::make_mut(&mut live.0).insert(ProjectId("other".into()), Arc::new(other));
    assert_eq!(owner(&live, "/old/a"), Err(Error::Denied));
    let other = Arc::make_mut(&mut live.0).get_mut(&ProjectId("other".into())).unwrap();
    Arc::make_mut(other).teams.insert(TeamId("there".into()), attachment(Path::new("/old"), 6));
    assert_eq!(owner(&live, "/old/a"), Ok((false, 6)));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_aliases_keep_the_same_owner_for_listed_documents_and_styles() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let short = dir.path();
    let full = short.canonicalize().unwrap();
    fs::write(short.join("style.css"), "p { color: red }").unwrap();
    fs::write(
        short.join("page.html"),
        r#"<link rel="stylesheet" href="style.css"><p>hello</p>"#,
    )
    .unwrap();
    for (root, listed) in [(short, full.as_path()), (full.as_path(), short)] {
        let html = render_html(&service(root), &listed.join("page.html")).unwrap();
        assert!(html.contains("p{color:red;}"));
    }
    let mut live = roots(short);
    let teams = &mut project(&mut live).teams;
    teams.insert(TeamId("shared".into()), attachment(&full, 2));
    teams.insert(TeamId("inner".into()), attachment(&full.join("site"), 3));
    let path = short.join("site/a");
    let name = path.to_str().unwrap();
    assert_eq!(domain::select(&live, name).unwrap().directory.generation, 3);
    project(&mut live).teams.insert(
        TeamId("duplicate".into()),
        attachment(&short.join("site"), 4),
    );
    assert_eq!(domain::select(&live, name), Err(Error::Denied));
    let other = roots(Path::new("/tmp"));
    assert_eq!(domain::select(&other, "/private/tmp-other/a"), Err(Error::Denied));
}

#[test]
fn the_clicked_assignment_must_match_the_nearest_owner_before_reading() {
    let mut live = roots(Path::new("/work"));
    project(&mut live).teams.insert(
        TeamId("nested".into()),
        attachment(Path::new("/work/site"), 2),
    );
    let old = attachment(Path::new("/old"), 3);
    project(&mut live).starts.insert("/old".into(), old);
    let service = Arc::new(Previews::new(|_| false, move || live.clone()));
    let start = |target: &domain::PreviewTarget| {
        service.begin_for("request".into(), "/work/site/a".into(), Some(target))
    };
    let mut target = domain::PreviewTarget {
        project: "project".into(),
        instance: "attempt".into(),
        team: None,
        assigned_at: 1,
        start: None,
    };
    assert!(matches!(start(&target), Err(Error::Denied)));
    for (named, opens) in [(None, false), (Some("/work/site"), false), (Some("/old/"), true)] {
        target.start = named.map(Into::into);
        let begun = service.begin_for("old".into(), "/old/a".into(), Some(&target));
        assert_eq!(begun.is_ok(), opens, "{named:?}");
    }
    target.start = None;
    target.team = Some("nested".into());
    assert!(start(&target).is_ok());
    target.assigned_at = 0;
    assert!(matches!(start(&target), Err(Error::Denied)));
    target.assigned_at = 1;
    target.instance = "other".into();
    assert!(matches!(start(&target), Err(Error::Denied)));
    target.instance = "attempt".into();
    target.project = "other".into();
    assert!(matches!(start(&target), Err(Error::Denied)));
}

#[test]
fn owner_and_file_must_still_match_when_publishing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, "same").unwrap();
    let current = Arc::new(Mutex::new(roots(dir.path())));
    let latest = current.clone();
    let service = Arc::new(Previews::new(
        |_| false,
        move || latest.lock().unwrap().clone(),
    ));
    let first = request(&service, &path).open().unwrap();
    let reading = request(&service, &path);
    let result = reading.read(|_, _, _| {
        folder(&mut current.lock().unwrap()).generation += 1;
        Ok(())
    });
    drop(reading);
    assert_eq!(result, Err(Error::Denied));
    assert_ne!(
        first.version,
        request(&service, &path).open().unwrap().version
    );
    let queued = request(&service, &path);
    project(&mut current.lock().unwrap()).instance = "next".into();
    assert_eq!(queued.open().unwrap_err(), Error::Denied);
    // The last pane leaves its directory while the file is being read.
    folder(&mut current.lock().unwrap()).cwd = "/elsewhere".into();
    let held = attachment(dir.path(), 9);
    project(&mut current.lock().unwrap()).starts.insert(held.cwd.clone(), held.clone());
    let result = request(&service, &path).read(|_, _, _| {
        project(&mut current.lock().unwrap()).starts.clear();
        Ok(())
    });
    assert_eq!(result, Err(Error::Denied));
    project(&mut current.lock().unwrap()).starts.insert(held.cwd.clone(), held);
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
    assert_eq!(
        request(&service, &dir.path().join("link")).open().unwrap_err(),
        Error::Symlink
    );
    assert!(request(&service, &dir.path().join("via/file")).open().is_err());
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

#[cfg(target_os = "macos")]
#[test]
fn the_last_pdf_page_is_a_rotated_static_crop_bound_to_the_open_version() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::fmt::Write;

    // The second page has a red lower-left corner inside an offset crop.
    let content = "1 0 0 rg 10 20 50 25 re f";
    let mut pdf = String::from("%PDF-1.4\n");
    let mut xref = String::from("xref\n0 6\n0000000000 65535 f \n");
    for (i, object) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 300 200] /Resources << >> >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Page /Parent 2 0 R /CropBox [10 20 210 120] /Rotate 90 /Contents 5 0 R >>",
        &format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ]
    .iter()
    .enumerate()
    {
        writeln!(xref, "{:010} 00000 n ", pdf.len()).unwrap();
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", i + 1).unwrap();
    }
    let offset = pdf.len();
    writeln!(
        pdf,
        "{xref}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF"
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.dat");
    fs::write(&path, pdf).unwrap();
    let service = service(dir.path());
    let opened = request(&service, &path).open().unwrap();
    let render = |page| {
        request(&service, &path).render(&opened.version, PreviewMode::Pdf { page, width: 200 })
    };
    assert_eq!(render(3).unwrap_err(), Error::Invalid);
    let PreviewRender::Pdf {
        src,
        width,
        height,
        page,
        pages,
    } = render(2).unwrap()
    else {
        panic!("expected a page")
    };
    assert_eq!((width, height, page, pages), (200, 400, 2, 2));
    let bytes = STANDARD
        .decode(src.strip_prefix("data:image/png;base64,").unwrap())
        .unwrap();
    let image = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!(image.dimensions(), (200, 400));
    assert_eq!(image.get_pixel(10, 10).0, [255, 0, 0, 255]);
    assert_eq!(image.get_pixel(100, 200).0, [255; 4]);
    fs::write(&path, "%PDF-1.4\nbroken").unwrap();
    assert_eq!(render(2).unwrap_err(), Error::Changed);
    let updated = request(&service, &path).open().unwrap();
    assert_eq!(
        request(&service, &path)
            .render(
                &updated.version,
                PreviewMode::Pdf {
                    page: 1,
                    width: 200
                }
            )
            .unwrap_err(),
        Error::Invalid
    );
}

#[test]
fn rendering_needs_the_original_owner_file_and_verified_pixels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photo.txt");
    let current = Arc::new(Mutex::new(roots(dir.path())));
    let latest = current.clone();
    let service = Arc::new(Previews::new(
        |_| false,
        move || latest.lock().unwrap().clone(),
    ));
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
    folder(&mut current.lock().unwrap()).generation += 1;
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

fn render_html(service: &Arc<Previews>, path: &Path) -> Result<String> {
    let opened = request(service, path).open()?;
    match request(service, path).render(&opened.version, PreviewMode::Html)? {
        PreviewRender::Html { html } => Ok(html),
        _ => panic!("expected a page"),
    }
}

#[test]
fn the_page_is_built_from_display_content_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.HTM");
    fs::write(&path,r#"<!DOCTYPE html><html><head>
        <meta http-equiv=refresh content="0;url=https://remote">
        <base href="https://remote/">
        <style>@import 'https://remote/style'; p {color: #196; background:url(https://remote/track)}
        @font-face { src: url(font.woff) }</style></head>
        <body onload="event"><script>window.__TAURI__</script>
        <p style="font-size: 15px; background: image-set('https://remote'); color: red">A &amp; B</p>
        <a href="javascript:action()" target="_top">Link</a>
        <iframe srcdoc="nested">nested</iframe><svg><script>hidden</script></svg>
        <img src="data:image/svg+xml,test" onerror="event" srcset="https://remote" alt="image">
        <form action="https://remote"><input autofocus></form>
        <span title="&quot;&gt;&lt;script&gt;">&lt;img&gt;</span></body></html>"#).unwrap();
    let html = render_html(&service(dir.path()), &path).unwrap();
    let safe = html.strip_prefix(domain::page::HEAD).unwrap();
    assert!(safe.contains("<style>p{color:#196;}</style>"), "{safe}");
    assert!(
        safe.contains("<p style=\"font-size:15px;color:red;\">A &amp; B</p>"),
        "{safe}"
    );
    assert!(safe.contains("<img alt=\"image\">"));
    assert!(safe.contains("&quot;&gt;&lt;script&gt;"));
    for forbidden in [
        "<script",
        "<svg",
        "<iframe",
        "<form",
        "<input",
        "<meta",
        "<base",
        "src=",
        "srcset",
        "onload",
        "onerror",
        "href=",
        "target=",
        "remote",
        "javascript:",
        "__TAURI__",
        "@import",
        "font-face",
        "image-set",
        "url(",
    ] {
        assert!(!safe.contains(forbidden), "{forbidden}: {safe}");
    }
}

#[test]
fn screen_styles_skip_disabled_and_print_rules_and_keep_commented_selectors() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let path = base.join("page.html");
    fs::write(base.join("hide.css"), "main {display: none}").unwrap();
    fs::write(base.join("show.css"), "/* heading */ .card {color:red}").unwrap();
    fs::write(
        &path,
        r#"<style media="print">p {display:none}</style>
        <style disabled="false">b {display:none}</style>
        <style media="screen and (max-width: 1px)">i {display:none}</style>
        <style media="print and (x, screen, y)">i {display:none}</style>
        <style media="print /*, all, */">i {display:none}</style>
        <style media="screen, print and (color)">i {color:green}</style>
        <link rel="stylesheet" media="print" href="hide.css">
        <link rel="stylesheet" disabled href="hide.css">
        <link rel="stylesheet" media="print and (color), /* note */ Screen" href="show.css">
        <style media="print and (color), /* note */ screen">u {color:red}</style>
        <style media="all">/* a */ p{color:blue} /* b */ b{color:red}</style>
        <main class="card">visible</main>"#,
    )
    .unwrap();
    let html = render_html(&service(base), &path).unwrap();
    assert!(!html.contains("display:none"));
    assert!(html.contains("<style>.card{color:red;}</style>"));
    assert!(html.contains("<style>i{color:green;}</style>"));
    assert!(html.contains("<style>u{color:red;}</style>"));
    assert!(html.contains("<style>p{color:blue;}b{color:red;}</style>"));
    assert!(html.contains("visible"));
}

#[test]
fn relative_styles_images_and_css_urls_share_the_nearest_document_root() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let site = base.join("site");
    fs::create_dir_all(site.join("doc")).unwrap();
    fs::create_dir_all(site.join("theme")).unwrap();
    let image = site.join("a b.png");
    image::DynamicImage::new_rgb8(2, 2).save(&image).unwrap();
    fs::copy(&image, base.join("outside.png")).unwrap();
    symlink(base.join("outside.png"), site.join("linked.png")).unwrap();
    fs::write(
        site.join("theme/site.css"),
        r#".ok { background-image: url('../a%20b.png'); padding: 4px; }"#,
    )
    .unwrap();
    let path = site.join("doc/page.html");
    fs::write(
        &path,
        r#"<link rel="stylesheet" href="../theme/site.css">
        <div class="ok"><img src="../a%20b.png?cache=1#test">
        <img src="../linked.png" alt="link"><img src="../../outside.png" alt="parent">
        <img src="%2e%2e/%2e%2e/outside.png" alt="encoded">
        <img src="file:///outside.png"><img src="//remote/track"></div>"#,
    )
    .unwrap();
    let mut live = roots(base);
    project(&mut live)
        .teams
        .insert(TeamId("other".into()), attachment(&site, 2));
    let service = Arc::new(Previews::new(|_| false, move || live.clone()));
    let html = render_html(&service, &path).unwrap();
    assert!(html.contains(".ok{background-image:url(data:image/png;base64,"));
    assert!(html.contains(");padding:4px;}"));
    assert!(html.contains("<img src=\"data:image/png;base64,"));
    assert_eq!(html.matches("data:image/png;base64,").count(), 2);
    assert!(html.contains("<img alt=\"link\"><img alt=\"parent\">"));
    assert!(!html.contains("outside.png"));
}

#[test]
fn only_complete_html_is_renderable_and_limits_are_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    let path = dir.path().join("file.html");
    fs::write(&path, "a".repeat(TEXT_LIMIT as usize)).unwrap();
    assert!(render_html(&service, &path).is_ok());
    fs::write(&path, "a".repeat(TEXT_LIMIT as usize + 1)).unwrap();
    assert_eq!(render_html(&service, &path), Err(Error::TooLarge));
    fs::write(&path, "<div>".repeat(65)).unwrap();
    assert_eq!(render_html(&service, &path), Err(Error::TooLarge));
    fs::write(&path, "<br>".repeat(10_001)).unwrap();
    assert_eq!(render_html(&service, &path), Err(Error::TooLarge));
    let other = dir.path().join("drawing.svg");
    fs::write(&other, "<svg/>").unwrap();
    assert_eq!(render_html(&service, &other), Err(Error::Unsupported));
}

#[test]
fn the_tokenizer_bounds_pending_tags_and_keeps_split_utf8_text() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    let path = dir.path().join("page.html");
    let text = "€".repeat(4096);
    fs::write(&path, format!("<p>{text}</p>")).unwrap();
    assert!(render_html(&service, &path).unwrap().contains(&text));
    fs::write(&path, format!("<div title=\"{}\">", "x".repeat(16384))).unwrap();
    assert_eq!(render_html(&service, &path), Err(Error::TooLarge));
}

#[test]
fn repeated_resources_decode_once_and_charge_each_copy_before_publish() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    let path = dir.path().join("page.html");
    fs::write(&path, "page").unwrap();
    for name in ["big", "small", "bad"] {
        fs::write(dir.path().join(name), name).unwrap();
    }
    let req = request(&service, &path);
    let State::Reading(binding) = &req.state else {
        unreachable!();
    };
    let doc = Document::open(binding, &req.path).unwrap();
    let mut resources = resources::Resources::new(&req, &doc, binding);
    let raster = |width, height| domain::Raster {
        src: "pixels".into(),
        width,
        height,
    };
    let big = resources.image_with(&path, "big", |_, limit| {
        assert_eq!(limit, 8_000_000);
        Ok(raster(2500, 2000))
    });
    assert!(big.is_some());
    let never = |_: &[u8], _: u64| -> Result<domain::Raster> { panic!("decoded twice") };
    for _ in 0..12 {
        assert!(resources.image_with(&path, "./big?cache", never).is_none());
    }
    assert!(resources
        .image_with(&path, "bad", |_, limit| {
            assert_eq!(limit, 3_000_000);
            Err(Error::TooLarge)
        })
        .is_none());
    assert!(resources.image_with(&path, "bad", never).is_none());
    let small = resources.image_with(&path, "small", |_, _| Ok(raster(1000, 1000)));
    assert!(small.is_some());
    assert_eq!(resources.image_with(&path, "small#x", never), small);
    assert_eq!(resources.image_with(&path, "small", never), small);
    assert!(resources.image_with(&path, "small", never).is_none());
    assert!(resources.finish().is_ok());
    fs::write(dir.path().join("small"), "replacement").unwrap();
    assert_eq!(resources.finish(), Err(Error::Changed));
}

#[test]
fn the_document_and_styles_share_one_budget_and_images_have_a_request_limit() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(dir.path());
    let path = dir.path().join("page.html");
    let style = dir.path().join("site.css");
    let document = format!(
        "<link rel=stylesheet href=site.css>{}",
        "<img src=leaf.png>".repeat(25)
    );
    fs::write(&path, &document).unwrap();
    image::DynamicImage::new_rgb8(1, 1)
        .save(dir.path().join("leaf.png"))
        .unwrap();
    let mut css = "p{color:teal}".to_string();
    css.push_str(&" ".repeat(TEXT_LIMIT as usize - document.len() - css.len()));
    fs::write(&style, &css).unwrap();
    let html = render_html(&service, &path).unwrap();
    assert!(html.contains("p{color:teal;}"));
    assert_eq!(html.matches("data:image/png;base64,").count(), 23);
    css.push(' ');
    fs::write(&style, css).unwrap();
    assert!(!render_html(&service, &path).unwrap().contains("color:teal"));
}
