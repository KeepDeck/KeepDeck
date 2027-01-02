//! The journal on disk: one file per entry in one folder, written atomically —
//! a temporary file, fsync, rename, fsync of the folder — so a file is the old
//! entry or the new one, never half of either. Each entry's file name and
//! format, and how boot reads the files back. What an entry holds is the
//! domain's ([`crate::domain::journal`]).

use crate::domain::ids::OpId;
use crate::domain::journal::{Entry, Receipt};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

mod format1;

/// The format entries are written in. Format 1 is read too; an entry of a
/// newer format is never replayed.
pub const FORMAT: u32 = 2;

/// Where entries that are not replayed are kept, in the journal's folder.
const UNREAD: &str = "unread";

/// Where receipts are kept, in the journal's folder.
const CHECKOUTS: &str = "checkouts";

#[derive(Serialize, Deserialize)]
struct OnDisk {
    format: u32,
    #[serde(flatten)]
    entry: Entry,
}

/// The file an operation's entry lives in.
fn file_name(op: OpId) -> String {
    format!("{op}.json")
}

fn op_of(name: &str) -> Option<OpId> {
    let digits = name.strip_prefix("op-")?.strip_suffix(".json")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().map(OpId)
}

fn encode(entry: &Entry) -> Vec<u8> {
    let on_disk = OnDisk { format: FORMAT, entry: entry.clone() };
    serde_json::to_vec_pretty(&on_disk).expect("an entry is plain data")
}

/// What a write of `name` leaves when it is cut short.
fn temp_name(name: &str) -> String {
    format!(".{name}.tmp")
}

/// The file a write cut short was to become.
fn unfinished(name: &str) -> Option<&str> {
    name.strip_prefix('.')?.strip_suffix(".tmp")
}

/// Why a file in the journal is not one to replay or to prove anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// Not the file of an operation: `op-N.json` is the only name an entry has.
    StrayFile,
    /// A write cut short. The step it was written for never began.
    Unfinished,
    /// Not JSON, or JSON that names no format.
    Corrupt,
    /// It names its format and is no entry of it.
    Undecoded(u32),
    /// Written by a newer KeepDeck: after a downgrade it is never replayed.
    Newer(u32),
    /// The entry names another operation than its file.
    Misfiled(OpId),
    /// Not the receipt its name says.
    Receipt,
}

/// The entry in the file of `op`, or why it is not one.
fn decode(op: OpId, bytes: &[u8]) -> Result<Entry, Unreadable> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| Unreadable::Corrupt)?;
    let format = value.get("format").and_then(serde_json::Value::as_u64).ok_or(Unreadable::Corrupt)?;
    let format = u32::try_from(format).map_err(|_| Unreadable::Newer(u32::MAX))?;
    match format {
        FORMAT => {}
        1 => format1::entry(&mut value),
        0 => return Err(Unreadable::Undecoded(format)),
        _ => return Err(Unreadable::Newer(format)),
    }
    let on_disk: OnDisk = serde_json::from_value(value).map_err(|_| Unreadable::Undecoded(format))?;
    if on_disk.entry.op != op {
        return Err(Unreadable::Misfiled(on_disk.entry.op));
    }
    Ok(on_disk.entry)
}

/// A file boot went on without: never replayed, and never lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    /// Its name in the journal's folder, as boot found it.
    pub name: String,
    pub why: Unreadable,
    /// Where it is now, in the same folder. None: a write cut short, removed.
    pub kept: Option<String>,
}

/// What boot read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loaded {
    pub entries: Vec<Entry>,
    pub receipts: Vec<Receipt>,
    pub dropped: Vec<Dropped>,
}

/// The journal in one folder.
#[derive(Clone, Debug)]
pub struct DiskJournal {
    root: PathBuf,
    /// The lock file of the folder's claim. It lives in the same folder and
    /// is no entry: it is never read, dropped or moved. Its name is the
    /// claim's, handed in by whoever holds the claim.
    lock: String,
}

impl DiskJournal {
    pub fn new(root: PathBuf, lock: &str) -> DiskJournal {
        DiskJournal { root, lock: lock.to_owned() }
    }

    /// Write an operation's entry, whole, over the one it had.
    pub fn save(&self, entry: &Entry) -> io::Result<()> {
        self.write(&file_name(entry.op), &encode(entry))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let temp = self.root.join(temp_name(name));
        let mut file = OpenOptions::new().create(true).truncate(true).write(true).open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, self.root.join(name))?;
        self.sync_root()
    }

    // Separate from unfinished operations. A torn temporary file never
    // becomes proof, and a damaged receipt cannot prevent ordinary boot.
    fn receipts(&self) -> DiskJournal {
        DiskJournal::new(self.root.join(CHECKOUTS), "")
    }

    fn receipt_name(receipt: &Receipt) -> Option<String> {
        let attempt = receipt.attempt()?;
        if !attempt.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return None;
        }
        Some(format!("{attempt}.json"))
    }

    pub fn record(&self, receipt: &Receipt) -> io::Result<()> {
        let name = Self::receipt_name(receipt).ok_or(io::ErrorKind::InvalidData)?;
        let store = self.receipts();
        fs::create_dir_all(&store.root)?;
        self.sync_root()?;
        store.write(&name, &serde_json::to_vec(receipt)?)
    }

    /// The receipt in `name`, in either format. One that is not what its
    /// name says proves nothing.
    fn read_receipt(name: &str, bytes: &[u8]) -> Option<Receipt> {
        let mut value = serde_json::from_slice(bytes).ok()?;
        format1::receipt(&mut value);
        let receipt = serde_json::from_value(value).ok()?;
        (Self::receipt_name(&receipt).as_deref() == Some(name)).then_some(receipt)
    }

    /// Remove an operation's entry, and before it the receipts it has proven
    /// spent. Already gone is what a remove asks for.
    pub fn remove(&self, op: OpId, spent: &[Receipt]) -> io::Result<()> {
        if !spent.is_empty() {
            self.forget(spent)?;
        }
        self.remove_file(&file_name(op))
    }

    /// Only the very receipt goes: another record under its name stays.
    fn forget(&self, spent: &[Receipt]) -> io::Result<()> {
        let store = self.receipts();
        if !store.root.try_exists()? {
            return Ok(());
        }
        for receipt in spent {
            let Some(name) = Self::receipt_name(receipt) else { continue };
            let path = store.root.join(&name);
            match fs::read(&path) {
                Ok(bytes) if Self::read_receipt(&name, &bytes).as_ref() == Some(receipt) => fs::remove_file(&path)?,
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        store.sync_root()
    }

    /// Read the journal: every readable entry, in operation order, in the
    /// format it was written in — no file is rewritten here. An entry that is
    /// not replayed is set aside, or the next operation with its number would
    /// write over it. Nothing moves before every file is read.
    pub fn load(&self) -> io::Result<Loaded> {
        let mut loaded = Loaded::default();
        let store = self.receipts();
        if store.root.try_exists()? {
            for (name, bytes) in store.files()? {
                match Self::read_receipt(&name, &bytes) {
                    Some(receipt) => loaded.receipts.push(receipt),
                    None if unfinished(&name).is_some() => {}
                    None => {
                        let name = format!("{CHECKOUTS}/{name}");
                        loaded.dropped.push(Dropped { kept: Some(name.clone()), name, why: Unreadable::Receipt });
                    }
                }
            }
        }
        let mut refused = Vec::new();
        for (name, bytes) in self.files()? {
            let read = match op_of(&name) {
                Some(op) => decode(op, &bytes),
                None if unfinished(&name).and_then(op_of).is_some() => Err(Unreadable::Unfinished),
                None => Err(Unreadable::StrayFile),
            };
            match read {
                Ok(entry) => loaded.entries.push(entry),
                Err(why) => refused.push((name, why)),
            }
        }
        for (name, why) in refused {
            let kept = match why {
                Unreadable::StrayFile => Some(name.clone()),
                // It proves nothing: one that cannot be removed stops no start.
                Unreadable::Unfinished => self.remove_file(&name).err().map(|_| name.clone()),
                _ => Some(self.set_aside(&name)?),
            };
            loaded.dropped.push(Dropped { name, why, kept });
        }
        loaded.entries.sort_by_key(|entry| entry.op);
        Ok(loaded)
    }

    /// Move a file to [`UNREAD`], over nothing kept there before. Says where.
    fn set_aside(&self, name: &str) -> io::Result<String> {
        let folder = DiskJournal::new(self.root.join(UNREAD), "");
        fs::create_dir_all(&folder.root)?;
        let mut kept = name.to_owned();
        let mut copies = 1;
        while folder.root.join(&kept).try_exists()? {
            copies += 1;
            kept = format!("{name}.{copies}");
        }
        fs::rename(self.root.join(name), folder.root.join(&kept))?;
        folder.sync_root()?;
        self.sync_root()?;
        Ok(format!("{UNREAD}/{kept}"))
    }

    /// Every file in the folder but the claim's lock, with its bytes.
    fn files(&self) -> io::Result<Vec<(String, Vec<u8>)>> {
        let mut files = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            if name == self.lock {
                continue;
            }
            files.push((name, fs::read(entry.path())?));
        }
        files.sort();
        Ok(files)
    }

    fn remove_file(&self, name: &str) -> io::Result<()> {
        match fs::remove_file(self.root.join(name)) {
            Ok(()) => self.sync_root(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn sync_root(&self) -> io::Result<()> {
        File::open(&self.root)?.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::command::{Cmd, Command};
    use crate::domain::dir::Dir;
    use crate::domain::ids::{CommandId, PaneId, TeamId, ProjectId};
    use crate::domain::journal::{Removal, Sent, Step, Target, Work};
    use crate::domain::model::{Consent, Folder, SessionKey};

    /// The claim's lock file, as the app names it.
    const LOCK_FILE: &str = "lock";

    fn on_disk(dir: &std::path::Path) -> DiskJournal {
        DiskJournal::new(dir.to_path_buf(), LOCK_FILE)
    }
    use std::path::Path;

    fn test_project_id() -> ProjectId {
        ProjectId("ws-a1".into())
    }

    fn disband(op: u64) -> Entry {
        let team = TeamId("team-b2".into());
        Entry {
            op: OpId(op),
            project: test_project_id(),
            work: Work::Close {
                progress: Default::default(),
                target: Target::Team { team: team.clone() },
                teams: vec![team.clone()],
                panes: vec![PaneId(3), PaneId(4)],
                consent: Consent {
                    stops: vec![PaneId(3), PaneId(4)],
                    folders: vec![Folder {
                        repo: Dir::new("/repo"),
                        path: Dir::new("/repo/wt"),
                        branch: Some("kd/a1/1".into()),
                        stays: false,
                    }],
                    tickets: vec![],
                },
                removals: vec![Removal {
                    owner: None,
                    repo: Dir::new("/repo"),
                    path: Dir::new("/repo/wt"),
                    branches: vec!["kd/a1/1".into()],
                    observations: Default::default(),
                }],
                space: Some(Dir::new("/repo/.git")),
            },
            joined: vec![],
            commands: vec![Sent {
                command: Command { id: CommandId { op: OpId(op), index: 0 }, cmd: Cmd::RemoveTeam { project: test_project_id(), team } },
                settled: false,
                rejected: None,
            }],
            done: vec![Step::Checkout { path: Dir::new("/repo/wt") }],
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn an_entry_saved_is_read_back_whole_and_the_claim_lock_is_no_entry() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(LOCK_FILE), b"").unwrap();
        let journal = on_disk(dir.path());
        journal.save(&disband(5)).unwrap();
        assert_eq!(names(dir.path()), [LOCK_FILE, "op-5.json"], "no temporary file is left");
        let loaded = journal.load().unwrap();
        assert_eq!(loaded.entries, [disband(5)]);
        assert!(loaded.dropped.is_empty(), "the lock is not a stray: {:?}", loaded.dropped);
        assert!(dir.path().join(LOCK_FILE).exists());
    }

    #[test]
    fn a_checkout_receipt_survives_settlement_but_an_unfinished_copy_is_never_proof() {
        use crate::domain::journal::{Birth, CreationPlan, Directory, Ticket};
        let root = tempfile::tempdir().unwrap();
        let disk = on_disk(root.path());
        let checkout = Directory { device: 1, inode: 3, created: Some((4, 5)) };
        let receipt = Receipt {
            op: OpId(1), project: test_project_id(), team: TeamId("team".into()),
            ticket: Ticket {
                repo: Dir::new("/root"), path: Dir::new("/alias/wt"), branch: "review".into(), base: None, issue: None,
                plan: Some(Box::new(CreationPlan {
                    attempt: "abcd".into(), common: Dir::new("/root/.git"), common_id: (1, 2),
                    root_id: (1, 1), destination: Dir::new("/wt"), commit: "a".repeat(40), base_ref: None,
                })),
                birth: Some(Box::new(Birth {
                    admin: Directory { inode: 6, ..checkout }, checkout,
                    made_directory: true, branch_proven: true, branch_observation: Some("born".into()),
                })),
            },
        };
        disk.record(&receipt).unwrap();
        disk.remove(receipt.op, &[]).unwrap();
        fs::write(disk.receipts().root.join(".abcd.json.tmp"), serde_json::to_vec(&receipt).unwrap()).unwrap();
        let restored = on_disk(root.path()).load().unwrap();
        assert_eq!(restored.receipts, std::slice::from_ref(&receipt));
        assert!(restored.dropped.is_empty() && restored.entries.is_empty());

        // Spent, it goes before its entry. Another record under its name stays.
        let mut other = receipt.clone();
        other.op = OpId(7);
        disk.save(&disband(5)).unwrap();
        disk.remove(OpId(5), &[other]).unwrap();
        let held = disk.load().unwrap();
        assert!(held.entries.is_empty());
        assert_eq!(held.receipts, std::slice::from_ref(&receipt));
        for _ in 0..2 {
            disk.remove(OpId(5), std::slice::from_ref(&receipt)).unwrap();
            assert!(disk.load().unwrap().receipts.is_empty());
        }
        // One that cannot be read keeps the entry for the next launch.
        disk.save(&disband(5)).unwrap();
        fs::create_dir(disk.receipts().root.join("abcd.json")).unwrap();
        assert!(disk.remove(OpId(5), &[receipt]).is_err());
        assert_eq!(disk.load().unwrap().entries, [disband(5)]);
    }

    #[test]
    fn a_fork_entry_without_its_discard_yet_reads_back() {
        let entry = Entry {
            op: OpId(2),
            project: test_project_id(),
            work: Work::Fork {
                pane: PaneId(8),
                source: SessionKey { agent: "claude".into(), session: "s".into() },
                team: None,
                ticket: None,
                discard: None,
            },
            joined: vec![],
            commands: vec![],
            done: vec![],
        };
        assert_eq!(decode(OpId(2), &encode(&entry)), Ok(entry));
    }

    /// Journals that builds of format 1 wrote, `journal-1` by 47cda5583 and
    /// `journal-1-release` by 2027.01.01.1, and beside each the same
    /// operations in format 2. Every kind of work and command is in the first,
    /// in the shapes earlier builds left too.
    fn stored(folder: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stores").join(folder)
    }

    fn files_under(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(files_under(&path).into_iter().map(|(name, bytes)| (Path::new(path.file_name().unwrap()).join(name), bytes)));
            } else {
                files.insert(path.file_name().unwrap().into(), fs::read(&path).unwrap());
            }
        }
        files
    }

    fn copy_of(folder: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(CHECKOUTS)).unwrap();
        for (name, bytes) in files_under(&stored(folder)) {
            fs::write(dir.path().join(name), bytes).unwrap();
        }
        dir
    }

    #[test]
    fn every_operation_and_receipt_of_format_1_reads_as_it_was_and_is_written_in_format_2() {
        for (old, new, count) in [("journal-1", "journal-2", 22), ("journal-1-release", "journal-2-release", 8)] {
            let dir = copy_of(old);
            let before = files_under(dir.path());
            let journal = on_disk(dir.path());
            let loaded = journal.load().unwrap();
            assert_eq!(loaded.dropped, [], "{old}");
            assert_eq!(loaded.entries.len() + loaded.receipts.len(), count, "{old}");
            assert_eq!(files_under(dir.path()), before, "reading rewrites nothing");

            for entry in &loaded.entries {
                journal.save(entry).unwrap();
            }
            for receipt in &loaded.receipts {
                journal.record(receipt).unwrap();
            }
            let json = |files: std::collections::BTreeMap<PathBuf, Vec<u8>>| {
                files.into_iter().map(|(name, bytes)| (name, serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())).collect::<Vec<_>>()
            };
            let (written, expected) = (json(files_under(dir.path())), json(files_under(&stored(new))));
            assert_eq!(written.len(), expected.len(), "{new}");
            for (written, expected) in written.into_iter().zip(expected) {
                assert_eq!(written, expected);
            }
            assert_eq!(journal.load().unwrap(), loaded, "{new}");
        }
    }

    /// The operation names its receipt in full, and both were written with the
    /// old keys: the same record only once both are read.
    #[test]
    fn an_old_operation_that_removed_its_worktree_takes_the_old_receipt_along() {
        let dir = copy_of("journal-1");
        let journal = on_disk(dir.path());
        let loaded = journal.load().unwrap();
        let Work::Close { removals, .. } = &loaded.entries[0].work else { panic!("{:?}", loaded.entries[0]) };
        let spent = removals[0].owner.as_deref().unwrap();
        journal.remove(loaded.entries[0].op, std::slice::from_ref(spent)).unwrap();
        let left = journal.load().unwrap();
        assert_eq!(left.entries, loaded.entries[1..]);
        assert_eq!(left.receipts, loaded.receipts.iter().filter(|receipt| *receipt != spent).cloned().collect::<Vec<_>>());
        assert_eq!(left.receipts.len() + 1, loaded.receipts.len());
    }

    /// Boot goes on without it, as without an entry that was never there, and
    /// its bytes outlive the next operation of the same number.
    #[test]
    fn an_entry_that_is_not_replayed_is_kept_whole_over_none_kept_before() {
        let edited = |edit: fn(&mut serde_json::Value)| {
            let mut value: serde_json::Value = serde_json::from_slice(&fs::read(stored("journal-1/op-2.json")).unwrap()).unwrap();
            edit(&mut value);
            serde_json::to_vec(&value).unwrap()
        };
        let dir = tempfile::tempdir().unwrap();
        let journal = on_disk(dir.path());
        journal.save(&disband(1)).unwrap();
        for (copy, (bytes, why)) in [
            (b"{\"format\": 1, \"op\": 2, \"work\": ".to_vec(), Unreadable::Corrupt),
            (edited(|entry| drop(entry.as_object_mut().unwrap().remove("format"))), Unreadable::Corrupt),
            (edited(|entry| entry["work"]["kind"] = "unheard".into()), Unreadable::Undecoded(1)),
            (edited(|entry| entry["format"] = FORMAT.into()), Unreadable::Undecoded(FORMAT)),
            (edited(|entry| entry["format"] = (FORMAT + 1).into()), Unreadable::Newer(FORMAT + 1)),
            (edited(|entry| entry["op"] = 9.into()), Unreadable::Misfiled(OpId(9))),
        ].into_iter().enumerate() {
            fs::write(dir.path().join("op-2.json"), &bytes).unwrap();
            let loaded = journal.load().unwrap();
            assert_eq!(loaded.entries, [disband(1)], "{why:?}");
            let kept = if copy == 0 { "unread/op-2.json".to_owned() } else { format!("unread/op-2.json.{}", copy + 1) };
            assert_eq!(loaded.dropped, [Dropped { name: "op-2.json".into(), why, kept: Some(kept.clone()) }]);
            journal.save(&disband(2)).unwrap();
            assert_eq!(fs::read(dir.path().join(kept)).unwrap(), bytes, "{why:?}");
            journal.remove(OpId(2), &[]).unwrap();
        }
    }

    #[test]
    fn a_receipt_that_does_not_read_proves_nothing_and_stays() {
        let dir = copy_of("journal-1");
        let path = dir.path().join("checkouts/ffff.json");
        fs::write(&path, b"{\"op\": 5, ").unwrap();
        let loaded = on_disk(dir.path()).load().unwrap();
        assert_eq!(loaded.receipts.len(), 2);
        let name = "checkouts/ffff.json".to_owned();
        assert_eq!(loaded.dropped, [Dropped { kept: Some(name.clone()), name, why: Unreadable::Receipt }]);
        assert_eq!(fs::read(path).unwrap(), b"{\"op\": 5, ");
    }

    #[test]
    fn a_save_cut_short_leaves_the_old_entry_and_boot_removes_the_stray() {
        let dir = tempfile::tempdir().unwrap();
        let journal = on_disk(dir.path());
        journal.save(&disband(4)).unwrap();
        // A crash between the temporary file and the rename.
        fs::write(dir.path().join(".op-4.json.tmp"), b"{\"format\": 1, \"op\":").unwrap();
        let loaded = journal.load().unwrap();
        assert_eq!(loaded.entries, [disband(4)], "the old entry, whole");
        assert_eq!(loaded.dropped, [Dropped { name: ".op-4.json.tmp".into(), why: Unreadable::Unfinished, kept: None }]);
        assert_eq!(names(dir.path()), ["op-4.json"]);
    }

    /// The next operation of its number would write over it where it is.
    #[cfg(unix)]
    #[test]
    fn an_entry_that_cannot_be_set_aside_stops_the_read_and_stays() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("op-4.json"), b"not json").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let loaded = on_disk(dir.path()).load();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(loaded.is_err(), "{loaded:?}");
        assert_eq!(fs::read(dir.path().join("op-4.json")).unwrap(), b"not json");
    }

    #[test]
    fn entries_load_in_operation_order() {
        let dir = tempfile::tempdir().unwrap();
        let journal = on_disk(dir.path());
        for op in [12, 3, 7] {
            journal.save(&disband(op)).unwrap();
        }
        let ops: Vec<_> = journal.load().unwrap().entries.iter().map(|entry| entry.op).collect();
        assert_eq!(ops, [OpId(3), OpId(7), OpId(12)]);
    }

    #[test]
    fn removing_what_is_gone_is_done() {
        let dir = tempfile::tempdir().unwrap();
        let journal = on_disk(dir.path());
        journal.save(&disband(9)).unwrap();
        journal.remove(OpId(9), &[]).unwrap();
        assert!(names(dir.path()).is_empty());
        journal.remove(OpId(9), &[]).unwrap();
    }

    /// The claim's file is never read. One that is merely called "lock" is a
    /// stray like any other: named, and left where it is.
    #[test]
    fn the_lock_left_alone_is_the_one_the_claim_names() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("claim.lock"), b"").unwrap();
        fs::write(dir.path().join("lock"), b"").unwrap();
        let loaded = DiskJournal::new(dir.path().to_path_buf(), "claim.lock").load().unwrap();
        assert_eq!(loaded.dropped.iter().map(|dropped| dropped.name.as_str()).collect::<Vec<_>>(), ["lock"]);
        assert_eq!(names(dir.path()), ["claim.lock", "lock"]);
    }
}
