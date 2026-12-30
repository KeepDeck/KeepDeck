//! An adapter for tests: what it says it applied is its client config, and a
//! file in the pane's folder tells that its client was let go. It connects
//! only once the folder has no file [`HOLD`].
use super::{Adapter, Connected, Request};
use std::path::PathBuf;

pub(crate) const PLUGIN: &str = "test.adapter";
pub(crate) const LET_GO: &str = "client-let-go";
pub(crate) const HOLD: &str = "hold";
pub(crate) const CONNECTING: &str = "connecting";

pub(super) static ADAPTER: Adapter = Adapter {
    plugin: PLUGIN,
    connect,
    mcp: |_, _, _, _| None,
    report: |_, _, _, _| None,
    role_installed: |_, _, _| false,
};

struct Held(PathBuf);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.0, "");
    }
}

fn connect(request: Request<'_>) -> Result<Connected, String> {
    let applied = serde_json::from_str(request.config).map_err(|_| "invalid test config")?;
    let folder = PathBuf::from(request.spec.cwd.as_deref().ok_or("no folder")?);
    let _ = std::fs::write(folder.join(CONNECTING), "");
    while folder.join(HOLD).exists() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(Connected { client: Box::new(Held(folder.join(LET_GO))), applied })
}
