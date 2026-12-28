//! Images referenced by a document are opened automatically. Even if several
//! projects are open, a document can only refer to files under its own root.

use std::{fs, io::Read, path::Path};

use base64::{engine::general_purpose::STANDARD, Engine};
use image::ImageFormat;
use keepdeck_fs::beneath::{open_beneath, open_dir};
use url::Url;

use super::read::MAX_FILE_BYTES;
use crate::containment::document_root;

#[tauri::command(async)]
pub fn project_fs_read_image(
    document_path: String,
    source: String,
    roots: Vec<String>,
) -> Result<String, ()> {
    let source = source.trim();
    if source.is_empty()
        || source.starts_with(['/', '?', '#'])
        || source.contains('\\')
        || source.chars().any(|c| c.is_ascii_control())
        || Url::parse(source) != Err(url::ParseError::RelativeUrlWithoutBase)
        || !Path::new(&document_path).is_absolute()
    {
        return Err(());
    }

    let document = fs::canonicalize(document_path).map_err(|_| ())?;
    let root = document_root(&document, &roots).ok_or(())?;
    if !document.is_file() {
        return Err(());
    }

    // URL joining handles ../, query strings, fragments and percent encoding.
    // Only the decoded path goes through the no-symlink descriptor walk.
    let target = Url::from_file_path(&document)?
        .join(source)
        .map_err(|_| ())?
        .to_file_path()?;
    let relative = target.strip_prefix(&root).map_err(|_| ())?;
    let dir = open_dir(&root).map_err(|_| ())?;
    let file = open_beneath(&dir, relative).map_err(|_| ())?;
    let meta = file.metadata().map_err(|_| ())?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(());
    }
    encode_raster(&bytes)
}

/// Only raster payloads with known signatures can become inline image URLs.
fn encode_raster(bytes: &[u8]) -> Result<String, ()> {
    match image::guess_format(bytes) {
        Ok(
            format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP),
        ) => {
            let mut data = format!("data:{};base64,", format.to_mime_type());
            STANDARD.encode_string(bytes, &mut data);
            Ok(data)
        }
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn resolves_relative_to_the_document_and_uses_the_file_signature() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("docs")).unwrap();
        let doc = root.join("docs/README.md");
        fs::write(&doc, "").unwrap();
        let png = include_bytes!("../../icons/128x128@2x.png");
        fs::write(root.join("team photo"), png).unwrap();
        let data = project_fs_read_image(
            doc.display().to_string(),
            "../team%20photo?v=3#logo".into(),
            vec![root.display().to_string()],
        )
        .unwrap();
        assert_eq!(
            data,
            format!("data:image/png;base64,{}", STANDARD.encode(png))
        );
    }

    #[test]
    fn confines_automatic_reads_to_the_closest_root_without_following_links() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let tree = root.join("worktree");
        fs::create_dir(&tree).unwrap();
        let doc = tree.join("README.md");
        fs::write(&doc, "").unwrap();
        let png = include_bytes!("../../icons/128x128@2x.png");
        fs::write(root.join("other.png"), png).unwrap();
        symlink(root, tree.join("outside")).unwrap();
        symlink(root.join("other.png"), tree.join("link.png")).unwrap();
        fs::write(tree.join("fake.png"), "<svg/>").unwrap();
        fs::write(tree.join("big.png"), png).unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(tree.join("big.png"))
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let roots = vec![root.display().to_string(), tree.display().to_string()];
        for src in [
            "../other.png",
            "%2e%2e/other.png",
            "..%2fother.png",
            "outside/other.png",
            "link.png",
            "fake.png",
            "big.png",
            "https://example.org/a.png",
            "//example.org/x",
            "data:image/png;base64,AAAA",
            "/other.png",
            &Url::from_file_path(root.join("other.png"))
                .unwrap()
                .to_string(),
        ] {
            assert!(
                project_fs_read_image(doc.display().to_string(), src.into(), roots.clone())
                    .is_err(),
                "{src}"
            );
        }
        assert!(
            project_fs_read_image(doc.display().to_string(), "../other.png".into(), vec![])
                .is_err()
        );
    }
}
