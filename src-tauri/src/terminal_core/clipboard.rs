//! The terminals' clipboard: the terminal feature's `Clipboard` port over
//! the app's clipboard plugin. One thread writes and reads, so a terminal's
//! feeder never waits on the pasteboard. Each write replaces the clipboard,
//! so the thread writes only the newest text waiting: a text given while an
//! older one still waits takes its place — a program flooding OSC 52 costs
//! one pasteboard write at a time, and the waiting texts one text's memory.
//! A text the pasteboard refuses is dropped. Reads wait their turn behind
//! the text waiting, in the order asked, and are answered on the thread:
//! the pasteboard's text, or its image saved to a temp PNG
//! (`crate::clipboard`). The plugin is looked up at each write and read: an
//! app built without it — the host harness, which must not touch this
//! machine's pasteboard — writes nothing, and reads none.

use std::collections::VecDeque;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use keepdeck_terminal::domain::clipboard::{Clipboard, Reply};
use tauri::{AppHandle, Manager, Runtime};

use crate::clipboard::image_file;

/// The clipboard plugin, written and read by a thread of its own. Dropping
/// it ends the thread once the text and the reads waiting, if any, are
/// done.
pub struct PluginClipboard {
    waiting: Arc<Waiting>,
}

/// The newest text not written yet, the reads not answered yet, and
/// whether the thread is to end once none waits.
#[derive(Default)]
struct Waiting {
    slot: Mutex<Slot>,
    /// Told when a text is given, a read asked, or the thread is to end.
    moved: Condvar,
}

#[derive(Default)]
struct Slot {
    text: Option<String>,
    reads: VecDeque<Read>,
    closed: bool,
}

/// A read of the pasteboard, and who hears what it found.
enum Read {
    Text(Reply),
    ImageFile(Reply),
}

/// What the thread does next.
enum Job {
    Write(String),
    Read(Read),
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
                while let Some(job) = writer.take() {
                    // The plugin panics once the app's exit has let its
                    // pasteboard go: that text or read is lost, not the
                    // thread.
                    let _ = panic::catch_unwind(AssertUnwindSafe(|| {
                        in_pool(|| {
                            let plugin =
                                app.try_state::<tauri_plugin_clipboard_manager::Clipboard<R>>();
                            match job {
                                Job::Write(text) => {
                                    if let Some(plugin) = plugin {
                                        let _ = plugin.write_text(text);
                                    }
                                }
                                Job::Read(Read::Text(reply)) => {
                                    reply(plugin.and_then(|plugin| plugin.read_text().ok()));
                                }
                                Job::Read(Read::ImageFile(reply)) => {
                                    reply(plugin.and_then(|plugin| image_file(&plugin)));
                                }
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

    fn text(&self, reply: Reply) {
        self.waiting.read(Read::Text(reply));
    }

    fn image_file(&self, reply: Reply) {
        self.waiting.read(Read::ImageFile(reply));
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

    /// `read` waits its turn, after the text waiting and the reads asked
    /// before it.
    fn read(&self, read: Read) {
        lock(&self.slot).reads.push_back(read);
        self.moved.notify_one();
    }

    /// The thread ends once no text or read waits.
    fn close(&self) {
        lock(&self.slot).closed = true;
        self.moved.notify_one();
    }

    /// What is next, waited for: the newest text waiting, then the reads in
    /// the order asked; none once the thread is to end and nothing waits.
    fn take(&self) -> Option<Job> {
        let mut slot = lock(&self.slot);
        loop {
            if let Some(text) = slot.text.take() {
                return Some(Job::Write(text));
            }
            if let Some(read) = slot.reads.pop_front() {
                return Some(Job::Read(read));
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

/// `write` inside an autorelease pool of its own: the thread lives as long
/// as the app, and what AppKit autoreleases for a pasteboard write or read
/// — a large copy's representations, an image — would otherwise wait in
/// the thread's own pool until it ends.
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
    use std::sync::mpsc;

    use super::*;

    /// What is next, as a test tells it: the text written, or the read —
    /// answered with `found`, its kind and what it heard returned.
    fn next(waiting: &Waiting, found: &str) -> Option<String> {
        match waiting.take()? {
            Job::Write(text) => Some(text),
            Job::Read(read) => {
                let (reply, kind) = match read {
                    Read::Text(reply) => (reply, "text"),
                    Read::ImageFile(reply) => (reply, "image"),
                };
                reply(Some(found.into()));
                Some(format!("{kind} read"))
            }
        }
    }

    /// A read that tells `heard` what it found.
    fn heard_by(heard: &mpsc::Sender<Option<String>>) -> Reply {
        let heard = heard.clone();
        Box::new(move |found| {
            let _ = heard.send(found);
        })
    }

    #[test]
    fn a_text_given_while_another_waits_takes_its_place() {
        let waiting = Waiting::default();
        waiting.give("first".into());
        waiting.give("second".into());
        assert_eq!(next(&waiting, "").as_deref(), Some("second"));
        waiting.give("third".into());
        assert_eq!(next(&waiting, "").as_deref(), Some("third"));
    }

    #[test]
    fn the_thread_ends_once_the_text_waiting_is_taken() {
        let waiting = Waiting::default();
        waiting.give("last".into());
        waiting.close();
        assert_eq!(next(&waiting, "").as_deref(), Some("last"));
        assert_eq!(next(&waiting, ""), None);
    }

    #[test]
    fn the_thread_waits_for_a_text() {
        let waiting = Arc::new(Waiting::default());
        let writer = Arc::clone(&waiting);
        let taken = thread::spawn(move || next(&writer, ""));
        waiting.give("given".into());
        assert_eq!(taken.join().unwrap().as_deref(), Some("given"));
    }

    #[test]
    fn reads_wait_behind_the_text_given_before_and_are_answered_in_order() {
        let waiting = Waiting::default();
        let (heard, found) = mpsc::channel();
        waiting.read(Read::ImageFile(heard_by(&heard)));
        waiting.give("copied".into());
        waiting.read(Read::Text(heard_by(&heard)));
        waiting.close();
        assert_eq!(next(&waiting, "").as_deref(), Some("copied"));
        assert_eq!(next(&waiting, "/tmp/a.png").as_deref(), Some("image read"));
        assert_eq!(next(&waiting, "ls").as_deref(), Some("text read"));
        assert_eq!(next(&waiting, ""), None, "the reads done, the thread ends");
        let found: Vec<Option<String>> = found.try_iter().collect();
        assert_eq!(found, [Some("/tmp/a.png".into()), Some("ls".into())]);
    }
}
