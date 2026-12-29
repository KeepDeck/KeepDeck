//! Build both halves of an absorbed checkout privately. Never replace
//! an existing module history or merge files into a populated directory.
use super::{clean, connection, submodule, Error, GitlinkPack, Outcome, Registration, Selection};
use crate::{
    checkout::Checkout,
    operation::remote::publish::Config,
    trusted::{self, Scratch},
};
use keepdeck_fs::beneath::{open_beneath, open_dir, stat_at, stat_of, Kind};
use rustix::fs::{mkdirat, renameat, renameat_with, Mode, RenameFlags};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::AtomicBool,
};
use Error::*;

impl From<trusted::Error> for Error {
    fn from(error: trusted::Error) -> Self {
        Transport(connection::Error::from(error))
    }
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Unavailable
    }
}

pub(super) struct Destination {
    parent: File,
    empty: Option<File>,
    path: PathBuf,
    admin: PathBuf,
    stage: Scratch,
}

fn empty(parent: &File, name: &OsStr) -> Result<Option<File>, Error> {
    match stat_at(parent, name) {
        Ok(s) if s.kind == Kind::Dir => Ok(Some(open_beneath(parent, Path::new(name))?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(Changed),
    }
}

fn identity(file: &File) -> Result<(u64, u64), Error> {
    let stat = stat_of(file)?;
    Ok((stat.dev, stat.ino))
}

fn parent(c: &Checkout, path: &Path) -> Result<File, Error> {
    let root = open_dir(c.selected())?;
    match path.parent().ok_or(Unsupported)? {
        p if p.as_os_str().is_empty() => Ok(root),
        p => Ok(open_beneath(&root, p)?),
    }
}

fn admin_parent(c: &Checkout, admin: &Path, create: bool) -> Result<Option<File>, Error> {
    let mut at = open_dir(&c.layout().private)?;
    for part in admin.parent().ok_or(Unsupported)?.iter() {
        at = match empty(&at, part)? {
            Some(dir) => dir,
            None if !create => return Ok(None),
            None => {
                mkdirat(&at, part, Mode::from_raw_mode(0o700)).map_err(|_| Changed)?;
                open_beneath(&at, Path::new(part))?
            }
        };
        if !matches!(stat_at(&at,OsStr::new("HEAD")),Err(e) if e.kind()==ErrorKind::NotFound) {
            return Err(Unsupported);
        }
    }
    if !matches!(stat_at(&at,admin.file_name().ok_or(Unsupported)?),Err(e) if e.kind()==ErrorKind::NotFound)
    {
        return Err(Busy);
    }
    Ok(Some(at))
}

// Both inputs are the final locations under verified absolute roots.
// The administrative name need not match the module's working path.
fn relative(from: &Path, to: &Path) -> PathBuf {
    let common = from.components().zip(to.components()).take_while(|(a, b)| a == b).count();
    let mut path = PathBuf::new();
    for _ in from.components().skip(common) {
        path.push("..");
    }
    path.extend(to.components().skip(common));
    path
}

impl Destination {
    pub(super) fn inspect(
        c: &Checkout,
        selection: &Selection,
        registration: &Registration,
    ) -> Result<Self, Error> {
        let path = PathBuf::from(std::str::from_utf8(&selection.path).map_err(|_| Unsupported)?);
        let parent = parent(c, &path)?;
        let admin = Path::new("modules").join(&registration.name);
        let empty = empty(&parent, path.file_name().ok_or(Unsupported)?)?;
        let stage = Scratch::empty()?;
        let dev = stat_of(&open_dir(stage.root())?)?.dev;
        if dev != stat_of(&parent)?.dev || dev != stat_of(&open_dir(&c.layout().private)?)?.dev {
            return Err(Unsupported);
        }
        let dest = Self {
            parent,
            empty,
            path,
            admin,
            stage,
        };
        dest.verify(c, selection)?;
        Ok(dest)
    }

    pub(super) fn verify(&self, c: &Checkout, selection: &Selection) -> Result<(), Error> {
        if submodule::child(c, &selection.path)?.is_some()
            || identity(&parent(c, &self.path)?)? != identity(&self.parent)?
            || empty(&self.parent, self.path.file_name().ok_or(Unsupported)?)?
                .as_ref()
                .map(identity)
                .transpose()?
                != self.empty.as_ref().map(identity).transpose()?
        {
            return Err(Changed);
        }
        admin_parent(c, &self.admin, false)?;
        Ok(())
    }

    pub(super) fn stage(
        &self,
        c: &Checkout,
        pack: &GitlinkPack,
        oid: &str,
        url: &str,
        cancelled: &AtomicBool,
    ) -> Result<(), Error> {
        let history = c.layout().private.join(&self.admin);
        let files = c.selected().join(&self.path);
        let admin = relative(&files, &history);
        let worktree = relative(&history, &files);
        let admin = admin.to_str().ok_or(Unsupported)?;
        let worktree = worktree.to_str().ok_or(Unsupported)?;
        if admin.contains(['\n', '\r']) || worktree.contains(['\n', '\r']) {
            return Err(Unsupported);
        }
        let tree = self.stage.root().join("tree");
        fs::create_dir(&tree)?;
        let git = |args: &[&str]| {
            let mut git = pack.store.git();
            git.env("GIT_WORK_TREE", &tree).args(args);
            trusted::run(git, Stdio::null(), 4096, cancelled)
        };
        connection::objects::check_checkout(&pack.store, oid, cancelled)?;
        git(&["config", "core.bare", "false"])?;
        git(&[
            "checkout",
            "--quiet",
            "--detach",
            "--no-recurse-submodules",
            oid,
            "--",
        ])?;
        git(&["config", "remote.origin.url", url])?;
        git(&[
            "config",
            "remote.origin.fetch",
            &super::config::fetch("origin"),
        ])?;
        git(&["config", "core.worktree", worktree])?;
        fs::File::create_new(tree.join(".git")).and_then(|mut f| {
            use std::io::Write;
            writeln!(f, "gitdir: {admin}")?;
            f.sync_all()
        })?;
        fs::rename(pack.store.root(), self.stage.root().join("admin"))?;
        Ok(())
    }

    pub(super) fn publish(
        &self,
        c: &Checkout,
        selection: &Selection,
        cfg: Config,
    ) -> Result<Outcome, Error> {
        let src = open_dir(self.stage.root())?;
        let modules = admin_parent(c, &self.admin, true)?.ok_or(Changed)?;
        let name = self.path.file_name().ok_or(Unsupported)?;
        self.verify(c, selection)?;
        c.verify().map_err(|_| Changed)?;
        renameat_with(
            &src,
            "admin",
            &modules,
            self.admin.file_name().ok_or(Unsupported)?,
            RenameFlags::NOREPLACE,
        )
        .map_err(|_| Changed)?;
        // A failure from here on can leave reusable history behind. Never
        // remove any published path, even if a later check fails.
        let finish = || -> Result<(), Error> {
            modules.sync_all()?;
            if self.empty.is_some() {
                renameat(&src, "tree", &self.parent, name).map_err(|_| Changed)?;
            } else {
                renameat_with(&src, "tree", &self.parent, name, RenameFlags::NOREPLACE)
                    .map_err(|_| Changed)?;
            }
            self.parent.sync_all()?;
            cfg.publish()?;
            let checkout = submodule::child(c, &selection.path)?.ok_or(Changed)?;
            clean(&checkout, Some(&selection.index))?;
            c.verify().map_err(|_| Changed)
        };
        Ok(if finish().is_ok() {
            Outcome::Completed
        } else {
            Outcome::Unknown
        })
    }
}
