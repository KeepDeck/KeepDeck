//! The terminals' clipboard: the terminal feature's `Clipboard` port over
//! the app's clipboard plugin. One thread writes, so a terminal's feeder
//! never waits on the pasteboard. Each write replaces the clipboard, so the
//! thread writes only the newest text waiting: a text given while an older
//! one still waits takes its place — a program flooding OSC 52 costs one
//! pasteboard write at a time, and the waiting texts one text's memory. A
//! text the pasteboard refuses is dropped. The plugin is looked up at each
//! write: an app built without it — the host harness, which must not write
//! this machine's pasteboard — writes nothing.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use keepdeck_terminal::domain::clipboard::Clipboard;
use tauri::{AppHandle, Manager, Runtime};

/// The clipboard plugin, written by a thread of its own. Dropping it ends
/// the thread once the text waiting, if any, is written.
pub struct PluginClipboard {
    waiting: Arc<Waiting>,
}

/// The newest text not written yet, and whether the writer is to end once
/// none waits.
#[derive(Default)]
struct Waiting {
    slot: Mutex<Slot>,
    /// Told when a text is given or the writer is to end.
    moved: Condvar,
}

#[derive(Default)]
struct Slot {
    text: Option<String>,
    closed: bool,
}

impl PluginClipboard {
    /// The writer thread started over `app`'s clipboard plugin; an error if
    /// it does not start.
    pub fn start<R: Runtime>(app: AppHandle<R>) -> io::Result<PluginClipboard> {
        let waiting = Arc::new(Waiting::default());
        let writer = Arc::clone(&waiting);
        thread::Builder::new()
            .name("keepdeck-terminal-clipboard".into())
            .spawn(move || {
                while let Some(text) = writer.take() {
                    // The plugin panics once the app's exit has let its
                    // pasteboard go: that text is lost, not the thread.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                        in_pool(|| {
                            if let Some(plugin) =
                                app.try_state::<tauri_plugin_clipboard_manager::Clipboard<R>>()
                            {
                                let _ = plugin.write_text(text);
                            }
                        });
                    }));
                }
            })?;
        Ok(PluginClipboard { waiting })
    }
}

impl Clipboard for PluginClipboard {
    fn write(&self, text: String) {
        self.waiting.give(text);
    }
}

impl Drop for PluginClipboard {
    fn drop(&mut self) {
        self.waiting.close();
    }
}

impl Waiting {
    /// `text` waits to be written, in place of any older one still waiting.
    fn give(&self, text: String) {
        lock(&self.slot).text = Some(text);
        self.moved.notify_one();
    }

    /// The writer ends once no text waits.
    fn close(&self) {
        lock(&self.slot).closed = true;
        self.moved.notify_one();
    }

    /// The newest text waiting, waited for; none once the writer is to end
    /// and none waits.
    fn take(&self) -> Option<String> {
        let mut slot = lock(&self.slot);
        loop {
            if let Some(text) = slot.text.take() {
                return Some(text);
            }
            if slot.closed {
                return None;
            }
            slot = self
                .moved
                .wait(slot)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// `write` inside an autorelease pool of its own: the writer thread lives
/// as long as the app, and what AppKit autoreleases for a pasteboard write
/// — a large copy's representations — would otherwise wait in the thread's
/// own pool until it ends.
#[cfg(target_os = "macos")]
fn in_pool(write: impl FnOnce()) {
    objc2::rc::autoreleasepool(|_| write());
}

#[cfg(not(target_os = "macos"))]
fn in_pool(write: impl FnOnce()) {
    write();
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_given_while_another_waits_takes_its_place() {
        let waiting = Waiting::default();
        waiting.give("first".into());
        waiting.give("second".into());
        assert_eq!(waiting.take().as_deref(), Some("second"));
        waiting.give("third".into());
        assert_eq!(waiting.take().as_deref(), Some("third"));
    }

    #[test]
    fn the_writer_ends_once_the_text_waiting_is_taken() {
        let waiting = Waiting::default();
        waiting.give("last".into());
        waiting.close();
        assert_eq!(waiting.take().as_deref(), Some("last"));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn the_writer_waits_for_a_text() {
        let waiting = Arc::new(Waiting::default());
        let writer = Arc::clone(&waiting);
        let taken = thread::spawn(move || writer.take());
        waiting.give("given".into());
        assert_eq!(taken.join().unwrap().as_deref(), Some("given"));
    }
}
