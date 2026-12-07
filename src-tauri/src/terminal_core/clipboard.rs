//! The terminals' clipboard: the terminal feature's `Clipboard` port over
//! the app's clipboard plugin. One thread writes the texts in the order
//! they come, so a terminal's feeder never waits on the pasteboard; a text
//! the pasteboard refuses is dropped. The plugin is looked up at each
//! write: an app built without it — the host harness, which must not write
//! this machine's pasteboard — writes nothing.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Sender};
use std::thread;

use keepdeck_terminal::domain::clipboard::Clipboard;
use tauri::{AppHandle, Manager, Runtime};

/// The clipboard plugin, written by a thread of its own. Dropping it ends
/// the thread once the texts given are written.
pub struct PluginClipboard {
    queue: Sender<String>,
}

impl PluginClipboard {
    /// The writer thread started over `app`'s clipboard plugin; an error if
    /// it does not start.
    pub fn start<R: Runtime>(app: AppHandle<R>) -> io::Result<PluginClipboard> {
        let (queue, queued) = mpsc::channel::<String>();
        thread::Builder::new()
            .name("keepdeck-terminal-clipboard".into())
            .spawn(move || {
                for text in queued {
                    // The plugin panics once the app's exit has let its
                    // pasteboard go: that text is lost, not the thread.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                        if let Some(plugin) =
                            app.try_state::<tauri_plugin_clipboard_manager::Clipboard<R>>()
                        {
                            let _ = plugin.write_text(text);
                        }
                    }));
                }
            })?;
        Ok(PluginClipboard { queue })
    }
}

impl Clipboard for PluginClipboard {
    fn write(&self, text: String) {
        let _ = self.queue.send(text);
    }
}
