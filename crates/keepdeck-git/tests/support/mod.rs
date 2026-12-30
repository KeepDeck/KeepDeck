use std::io::{Seek, Write};
use std::path::Path;
use std::process::Command;

pub(super) fn git(dir: &Path, args: &[&str], input: &[u8]) -> String {
    let mut stdin = tempfile::tempfile().unwrap();
    stdin.write_all(input).unwrap();
    stdin.rewind().unwrap();
    let output = Command::new("git")
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TEMPLATE_DIR", "")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .stdin(stdin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

pub(super) fn tree(dir: &Path, records: &[(&str, &str, &[u8])]) -> String {
    let mut bytes = Vec::new();
    for (mode, id, path) in records {
        write!(bytes, "{mode} {id}\t").unwrap();
        bytes.extend_from_slice(path);
        bytes.push(0);
    }
    git(dir, &["mktree", "-z"], &bytes)
}
