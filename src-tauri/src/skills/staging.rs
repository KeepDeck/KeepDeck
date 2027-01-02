//! Per-project staging: the skills a spawning agent is handed.
//!
//! A staging is global + project skills merged (a project skill wins a
//! name clash) and rebuilt from scratch on every request, so it can never
//! serve a deleted or stale skill. It is one view, `staging/<projectId>/skills/`
//! — the bare standard layout (`<skill>/SKILL.md` at top level) — and each
//! staged SKILL.md as text beside it. A CLI that takes a skills directory is
//! pointed at the view; any other layout a CLI reads is its plugin's to
//! build in its own project directory, from the text or from a copy of the
//! view (`fsWrite.copyDir`, which reads it while no stage can swap it and no
//! prune remove it).
//!
//! What of a skill's folder comes along is [`super::tree`]'s rule; how much is
//! this module's. The view as a whole is exactly what one copy may carry, so
//! a plugin's copy of it is never refused for its size. Every skill first
//! gets its place — its folder and SKILL.md — and then, in name order, its
//! files, up to what one skill may carry and while the view has room. A skill
//! whose files do not fit goes as its SKILL.md alone, and the stage says so,
//! beside whatever it left out of a skill and why: the user's to fix.
//!
//! A view's last file is its fingerprint ([`super::fingerprint`]): what it
//! holds, said inside it, so every copy of it says the same of itself. Its
//! place is the view's first reservation.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::forgotten::Gate;

use super::bundled::BundledSkill;
use super::fingerprint::{self, FINGERPRINT_COST, FINGERPRINT_FILE};
use super::library::{sorted_dirs, SKILL_FILE};
use super::tree::{self, Allowance, LeftOut, TreeCopy, Why};
use keepdeck_fs::write_atomic;

/// Per-project locks that serialize `stage()`. Tauri managed state, the
/// `RepoLocks` idiom: overlapping stagings for the SAME project share the
/// `.tmp-<project>` build dir and a multi-step swap — without serialization the
/// loser can delete the winner's published staging and leave a link into it
/// dangling. App-scoped (not a process static) so tests get isolated
/// instances. A poisoned lock (a panicked stage) is recovered — the next
/// stage rebuilds from scratch anyway. The complementary Hard policy and why
/// the two must not merge: see [`crate::keyed_locks`].
#[derive(Clone)]
pub struct SkillsLocks {
    inner: crate::keyed_locks::KeyedLocks<String>,
}

impl Default for SkillsLocks {
    fn default() -> Self {
        Self {
            inner: crate::keyed_locks::KeyedLocks::new(
                crate::keyed_locks::PoisonPolicy::Recover,
            ),
        }
    }
}

impl SkillsLocks {
    fn for_project(&self, project_id: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
        self.inner.for_key(project_id.to_string())
    }

    /// Take a project's lock under this map's poison policy.
    fn acquire<'a>(&self, lock: &'a std::sync::Mutex<()>) -> std::sync::MutexGuard<'a, ()> {
        self.inner.acquire(lock)
    }

    /// Run `read` while no staging of `project_id` runs: its view stays whole and
    /// in place until `read` is done.
    pub(crate) fn holding<T>(&self, project_id: &str, read: impl FnOnce() -> T) -> T {
        let lock = self.for_project(project_id);
        let _held = self.acquire(&lock);
        read()
    }
}

/// The project whose published view, `<staging>/<project>/skills`, holds `path`
/// (both real paths). A build-aside (`.tmp-<project>`, `.old-<project>`) is no view.
pub(super) fn view_project(staging: &Path, path: &Path) -> Option<String> {
    let mut parts = path.strip_prefix(staging).ok()?.components();
    let project_id = parts.next()?.as_os_str().to_str()?;
    (parts.next()?.as_os_str() == VIEW && !project_id.starts_with('.')).then(|| project_id.to_string())
}

/// The folder every project's staging lives in, under the skills `root`.
pub(super) fn staging_dir(root: &Path) -> PathBuf {
    root.join("staging")
}

/// The view inside one staging (or its build aside): what a CLI is pointed at.
pub(super) fn view_of(staging: &Path) -> PathBuf {
    staging.join(VIEW)
}

const VIEW: &str = "skills";

/// A project's staging (mirrors the TS `SkillsStagingViews`, camelCase):
/// the bare view's absolute path, and each staged skill's SKILL.md as text,
/// by name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillStagingDto {
    pub dir: String,
    pub skills: Vec<StagedSkill>,
}

/// One staged skill as text: the exact bytes its SKILL.md was staged from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StagedSkill {
    pub name: String,
    pub content: String,
}

/// A stage's answer (mirrors the TS `SkillsStage`, camelCase): the view —
/// none when nothing stages — and what it could not hand agents whole.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagingAnswer {
    pub view: Option<SkillStagingDto>,
    pub trims: Vec<StagingTrim>,
}

/// One skill staging could not hand out whole (mirrors the TS `StagingTrim`):
/// its scope and name, what became of it, and — for something left out of
/// it — the first such path inside the skill and how many there were.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagingTrim {
    /// `global` | `project` | `bundled`, the skill's `StoredSkill` scope.
    pub scope: &'static str,
    pub skill: String,
    pub kind: TrimKind,
    pub path: Option<String>,
    pub count: usize,
}

impl StagingTrim {
    fn of(scope: &'static str, skill: &str, kind: TrimKind) -> Self {
        Self { scope, skill: skill.to_string(), kind, path: None, count: 1 }
    }
}

/// What became of a skill, or of something in it. A closed set: the words
/// for each are the presentation's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrimKind {
    /// Handed as its SKILL.md alone: its files are more than one skill may
    /// carry.
    TooLarge,
    /// Handed as its SKILL.md alone: the skills before it filled the view.
    NoRoom,
    /// Not handed at all: not even its SKILL.md fits in the view.
    Omitted,
    /// Not handed at all: its SKILL.md is no small text file of its own.
    SkillFileUnreadable,
    /// Not handed at all: another skill holds its name in the view, one the
    /// volume takes for the same.
    SkillNameTaken,
    /// Left out of it: a link leading out of the skill.
    LinkOut,
    /// Left out of it: a link pointing at nothing.
    LinkDangles,
    /// Left out of it: a link back into a folder it sits in, or one that
    /// never ends.
    LinkCycle,
    /// Left out of it: neither a file nor a folder.
    Special,
    /// Left out of it: something that could not be read.
    Unreadable,
    /// Left out of it: another entry beside it holds its name in the copy,
    /// one the volume takes for the same.
    NameTaken,
    /// Left out of it: a path too long for the copy.
    PathTooLong,
}

impl From<Why> for TrimKind {
    fn from(why: Why) -> Self {
        match why {
            Why::LinkOut => TrimKind::LinkOut,
            Why::LinkDangles => TrimKind::LinkDangles,
            Why::LinkCycle => TrimKind::LinkCycle,
            Why::Special => TrimKind::Special,
            Why::Unreadable => TrimKind::Unreadable,
            Why::NameTaken => TrimKind::NameTaken,
            Why::PathTooLong => TrimKind::PathTooLong,
        }
    }
}

/// What a copy left out of one skill, one line per kind: the first path of
/// that kind, and how many.
fn left_out_trims(scope: &'static str, skill: &str, left_out: &[LeftOut]) -> Vec<StagingTrim> {
    let mut by_why: BTreeMap<Why, (&Path, usize)> = BTreeMap::new();
    for entry in left_out {
        by_why.entry(entry.why).or_insert((&entry.path, 0)).1 += 1;
    }
    by_why
        .into_iter()
        .map(|(why, (path, count))| StagingTrim {
            scope,
            skill: skill.to_string(),
            kind: why.into(),
            path: (!path.as_os_str().is_empty()).then(|| path.to_string_lossy().into_owned()),
            count,
        })
        .collect()
}

/// A library or bundled row the host judged unfit to hand any agent (no
/// usable description). The judgement is the host's TypeScript codec's —
/// the one SKILL.md reader — so this side only skips what it is told,
/// BEFORE the merge: a broken row never shadows a fit same-name one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExcludedSource {
    /// `global` | `project` | `bundled`, the row's `StoredSkill` scope.
    pub scope: String,
    pub project_id: Option<String>,
    pub name: String,
}

impl ExcludedSource {
    fn names(&self, scope: &str, project_id: Option<&str>, name: &str) -> bool {
        self.scope == scope && self.project_id.as_deref() == project_id && self.name == name
    }
}

/// What a stage is asked for: the project whose view it builds, the
/// bundled skills beside its library's, whether their features are on, and
/// the rows not to hand out.
pub(super) struct Asked<'a> {
    pub project_id: &'a str,
    pub tier: &'a [BundledSkill],
    pub claimed: bool,
    pub excluded: &'a [ExcludedSource],
}

/// Build the project's view, no larger than `most`.
pub(super) fn stage(
    locks: &SkillsLocks,
    gate: &Gate,
    root: &Path,
    most: Allowance,
    &Asked { project_id, tier, claimed, excluded }: &Asked,
) -> io::Result<StagingAnswer> {
    let library = root.join("library");
    let final_dir = staging_dir(root).join(project_id);

    // Overlapping same-project stagings share the tmp dir and the swap — serialize.
    let lock = locks.for_project(project_id);
    let _staging = locks.acquire(&lock);
    // Under the project's lock, the one its forgetting removes the views
    // under: a forgotten project gets no staging built back.
    gate.admit(&crate::forgotten::Source::from(project_id)).map_err(io::Error::other)?;

    // The registry result arrives as a plain bool from the tauri glue —
    // staging logic stays feature-free (the one-directional boundary).
    let mut trims = Vec::new();
    let mut sources = collect_sources(&library, project_id, tier, claimed, excluded, &mut trims);
    // Room is handed out in name order: the same library gets the same view
    // on every stage, whatever order its folders were made in.
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    let (sources, mut left) = reserve(sources, most, &mut trims);

    // Build aside, then swap: the view is never seen half-copied — only, for
    // the moment between the swap's two renames, absent (see below for why an
    // unchanged view is not swapped at all).
    let tmp = staging_dir(root).join(format!(".tmp-{project_id}"));
    match fs::remove_dir_all(&tmp) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => other?,
    }
    let view = view_of(&tmp);
    if !sources.is_empty() {
        fs::create_dir_all(&view)?;
    }
    let mut staged: Vec<StagedSkill> = Vec::new();
    let mut no_room = Tally::default();
    for (name, source) in &sources {
        // The two materialization contracts, enforced by the match arms:
        // LIBRARY — a source deleted between collection and here is
        // SKIPPED outright (re-materializing it from the collected bytes
        // would resurrect a deleted skill for one stage). BUNDLED — a
        // constant cannot vanish: the arm is UNCONDITIONAL.
        let dest = view.join(name);
        // Every skill's folder in the view is made here. A name the view
        // holds already is another skill's that the volume takes for the
        // same — one differing in case alone: that skill keeps it, and this
        // one is said instead of failing the view.
        match fs::create_dir(&dest) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                trims.push(StagingTrim::of(source.scope(), name, TrimKind::SkillNameTaken));
                continue;
            }
            other => other?,
        }
        let content: &str = match source {
            Source::Library { dir, content, scope } => {
                // Its place is reserved; its files get what one skill may
                // carry beside it, as far as the view still has room.
                let own = most.one_skill().less(Allowance::bare(content));
                let room = own.min(left);
                match tree::copy_tree(dir, &dest, room)? {
                    TreeCopy::Copied { used, left_out } => {
                        left = left.less(used);
                        trims.extend(left_out_trims(scope, name, &left_out));
                    }
                    TreeCopy::TooBig => {
                        if room == own {
                            trims.push(StagingTrim::of(scope, name, TrimKind::TooLarge));
                        } else {
                            no_room.add(scope, name, TrimKind::NoRoom);
                        }
                    }
                    // Its folder goes, and its reserved place stays unused:
                    // the view only ends up smaller than it may be.
                    TreeCopy::Gone => {
                        fs::remove_dir(&dest)?;
                        continue;
                    }
                }
                content
            }
            Source::Bundled(content) => content,
        };
        // The staged SKILL.md is written from the content read at collection
        // time — the same bytes handed out as text below, so a save racing
        // this loop cannot make the file and the text diverge.
        write_atomic(&dest.join(SKILL_FILE), content.as_bytes())?;
        staged.push(StagedSkill { name: name.clone(), content: content.to_string() });
    }
    trims.extend(no_room.0);
    // Built whole on every stage, published only when it differs. Every launch
    // stages, and the published view is what running CLIs read through their
    // links — outside any lock of ours: a swap under them leaves the view
    // briefly absent. A launch also holds its own stage's skills as text while
    // its plugin copies the view, so a newer view published meanwhile would not
    // match that text. An unchanged library therefore leaves the view as it is.
    let said = if sources.is_empty() { None } else { Some(fingerprint::of_view(&view)?) };
    let published = view_of(&final_dir);
    if said.is_some() && said == fingerprint::verified(&published) {
        fs::remove_dir_all(&tmp)?;
    } else {
        if let Some(said) = &said {
            fs::write(view.join(FINGERPRINT_FILE), said)?;
        }
        fs::create_dir_all(final_dir.parent().unwrap_or(root))?;
        // An emptied library swaps in nothing, so yesterday's view goes with it.
        swap_dir(&tmp, &final_dir, &staging_dir(root).join(format!(".old-{project_id}")))?;
    }
    let view = (!staged.is_empty()).then(|| SkillStagingDto {
        dir: published.to_string_lossy().into_owned(),
        skills: staged,
    });
    Ok(StagingAnswer { view, trims })
}

/// Every skill's place in the view before any skill's files: its folder and
/// SKILL.md, in name order, while a view of `most` has room. The skills that find
/// none are omitted, and said once — the first by name, with how many; the
/// rest share what is left for their files.
fn reserve(sources: Vec<(String, Source)>, most: Allowance, trims: &mut Vec<StagingTrim>) -> (Vec<(String, Source)>, Allowance) {
    let mut left = most.less(FINGERPRINT_COST);
    let mut placed = Vec::with_capacity(sources.len());
    let mut omitted = Tally::default();
    for (name, source) in sources {
        let bare = Allowance::bare(source.content());
        if left.covers(bare) {
            left = left.less(bare);
            placed.push((name, source));
        } else {
            omitted.add(source.scope(), &name, TrimKind::Omitted);
        }
    }
    trims.extend(omitted.0);
    (placed, left)
}

/// One trim for every skill a view-wide limit turned away — a library of
/// thousands is one line, not thousands: the first skill by name, and how
/// many.
#[derive(Default)]
struct Tally(Option<StagingTrim>);

impl Tally {
    fn add(&mut self, scope: &'static str, skill: &str, kind: TrimKind) {
        match &mut self.0 {
            Some(trim) => trim.count += 1,
            None => self.0 = Some(StagingTrim::of(scope, skill, kind)),
        }
    }
}

/// The materialization source: a library skill carries its dir (the tree
/// copy materializes its files), its scope, AND its collected content (the
/// staged SKILL.md is written from the bytes read at collection); a bundled
/// skill IS its constant — no dir, no vanish, unconditional.
pub(super) enum Source {
    Library { dir: PathBuf, content: String, scope: &'static str },
    Bundled(&'static str),
}

impl Source {
    fn content(&self) -> &str {
        match self {
            Source::Library { content, .. } => content,
            Source::Bundled(content) => content,
        }
    }

    fn scope(&self) -> &'static str {
        match self {
            Source::Library { scope, .. } => scope,
            Source::Bundled(_) => "bundled",
        }
    }
}

/// The project's effective skills — global first, project overrides by
/// name — with each SKILL.md's content read up front. A skill whose file
/// cannot be read (a link, no file, too large, non-UTF-8, permissions) is
/// SKIPPED, the same treatment `list()` gives it, and said in `trims`: one
/// broken skill must not take the whole project's staging down.
fn collect_sources(
    library: &Path,
    project_id: &str,
    tier: &[BundledSkill],
    claimed: bool,
    excluded: &[ExcludedSource],
    trims: &mut Vec<StagingTrim>,
) -> Vec<(String, Source)> {
    let skip = |scope: &str, project: Option<&str>, name: &str| {
        excluded.iter().any(|row| row.names(scope, project, name))
    };
    let mut sources: Vec<(String, Source)> = Vec::new();
    // THE MERGE ORDER (the shadow rule as code): retain-then-push means
    // the LAST source WINS, so the tier enters FIRST — each library
    // scope then shadows it naturally; a project skill outranks a global one
    // exactly as before. Appending the tier last would INVERT the
    // doctrine. The gate applies per skill: ungated always, gated only
    // while the resolved gate is true (content must obey the same gate as
    // its tools — advice for absent tools is actively misleading).
    for skill in tier.iter().filter(|s| s.gate.is_none() || claimed) {
        // The guard: a skill the host judged to have no usable description
        // stages NOWHERE. A description-less SKILL.md once became a palette
        // command whose empty frontmatter made a CLI refuse its ENTIRE
        // config and killed the agent at spawn; no consumer can choke on
        // what never lands. First-party content is pinned to always pass
        // (the host's bundledContent suite); a skip here means the binary
        // shipped broken and the warn names the const.
        if skip("bundled", None, skill.name) {
            log::warn!(
                "skills: bundled skill {} has no usable description — not staged",
                skill.name
            );
            continue;
        }
        sources.push((skill.name.to_string(), Source::Bundled(skill.content)));
    }
    for (scope, scope_project) in [("global", None), ("project", Some(project_id))] {
        let dir = match scope_project {
            None => library.join("global"),
            Some(project) => library.join("project").join(project),
        };
        let Ok(dirs) = sorted_dirs(&dir) else { continue };
        for skill in dirs {
            let name = skill.file_name().unwrap_or_default().to_string_lossy().into_owned();
            // The same guard, BEFORE the retain: skipping after it would
            // have already retained the garbage OVER the tier's valid
            // same-name skill, leaving BOTH dead (the incident's exact
            // shape). Skipping here never gathers the garbage, so the tier's
            // skill stages under the name: the shadow-FALLBACK semantics the
            // merge order exists for.
            if skip(scope, scope_project, &name) {
                log::warn!(
                    "skills: {} has a SKILL.md with no usable description — not staged (edit or delete it in the library)",
                    skill.display(),
                );
                continue;
            }
            let content = match tree::read_skill_file(&skill) {
                Ok(Some(content)) => content,
                Ok(None) => continue,
                Err(e) => {
                    log::warn!(
                        "skills: {} has an unreadable SKILL.md — skipped: {e}",
                        skill.display(),
                    );
                    trims.push(StagingTrim::of(scope, &name, TrimKind::SkillFileUnreadable));
                    continue;
                }
            };
            sources.retain(|(existing, _)| *existing != name);
            sources.push((
                name,
                Source::Library {
                    dir: skill,
                    content,
                    scope,
                },
            ));
        }
    }
    sources
}

/// Publish `tmp` at `final_dir` with the smallest possible outage: the old
/// dir is renamed aside (one syscall) rather than deleted in place, so a
/// reader — a link a plugin planted into the view, a CLI pointed at it —
/// sees the target missing only between two renames, not for a whole
/// recursive delete.
fn swap_dir(tmp: &Path, final_dir: &Path, trash: &Path) -> io::Result<()> {
    let _ = fs::remove_dir_all(trash);
    match fs::rename(final_dir, trash) {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => other?,
    }
    match fs::rename(tmp, final_dir) {
        // A tmp that was never created (nothing materialized) renames
        // nothing — the final_dir's absence above already left it clean.
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        other => other?,
    }
    let _ = fs::remove_dir_all(trash);
    Ok(())
}

/// Drop the stagings of projects that no longer exist. `.tmp-<id>` /
/// `.old-<id>` build leftovers follow the same liveness rule as the dirs
/// themselves, so an in-flight stage of a LIVE project can never lose its
/// build-aside dir to a concurrent prune. A view is removed under its
/// project's lock, like a stage swaps it, so a reader holding the view
/// ([`SkillsLocks::holding`]) finishes first. The library is user content and
/// is never touched.
pub(super) fn prune_views(locks: &SkillsLocks, root: &Path, live: &[String]) -> io::Result<()> {
    drop_views(locks, root, |id| !live.iter().any(|l| l == id))
}

/// One closed project's staging goes, its build-asides too.
pub(super) fn forget_views(locks: &SkillsLocks, root: &Path, project_id: &str) -> io::Result<()> {
    drop_views(locks, root, |id| id == project_id)
}

/// The stagings of every project that is `gone`, each under its
/// project's lock — the one a stage builds under. One that will not go
/// keeps none of the rest, and is said.
fn drop_views(locks: &SkillsLocks, root: &Path, gone: impl Fn(&str) -> bool) -> io::Result<()> {
    let leaving = sorted_dirs(&staging_dir(root))?.into_iter().filter(|dir| gone(&view_owner(dir)));
    keepdeck_fs::remove_each(leaving, |dir| locks.holding(&view_owner(dir), || fs::remove_dir_all(dir)))
}

/// The project a staging directory is of — its build-asides included.
fn view_owner(dir: &Path) -> String {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    name.strip_prefix(".tmp-").or_else(|| name.strip_prefix(".old-")).unwrap_or(&name).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills::tree::VIEW_MAX;
    use crate::skills::GateKey;
    use crate::skills::library::{delete, list, save};
    use crate::skills::test_support::{global, root, project};

    /// Library/tier content as an agent needs it: a frontmatter description.
    /// The host excludes anything without one before staging; the skip
    /// itself is pinned by the guard's own tests below.
    fn fm(desc: &str) -> String {
        format!("---\ndescription: {desc}\n---\n{desc}\n")
    }

    /// Project `ws-1`'s view of its library alone.
    const NOTHING_BUT_THE_LIBRARY: Asked<'static> = Asked { project_id: "ws-1", tier: &[], claimed: false, excluded: &[] };

    fn staged(
        root: &Path,
        project_id: &str,
        tier: &[BundledSkill],
        claimed: bool,
        excluded: &[ExcludedSource],
    ) -> Option<SkillStagingDto> {
        stage(&SkillsLocks::default(), &open(), root, VIEW_MAX, &Asked { project_id, tier, claimed, excluded }).unwrap().view
    }

    /// A commit gate with nothing forgotten.
    fn open() -> Gate {
        crate::forgotten::testing::Forget::default().gate()
    }

    #[test]
    fn a_forgotten_project_gets_no_staging_built_back() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("r")).unwrap();
        let forget = crate::forgotten::testing::Forget::default();
        forget.forget("ws-1");
        let refused = stage(&SkillsLocks::default(), &forget.gate(), &root, VIEW_MAX, &NOTHING_BUT_THE_LIBRARY).unwrap_err();
        assert!(refused.to_string().contains("closed"), "{refused}");
        assert!(!staging_dir(&root).exists(), "nothing staged");
        assert!(staged(&root, "ws-2", &[], false, &[]).is_some(), "another project stages on");
    }

    #[test]
    fn stage_builds_the_bare_view_with_project_override_and_assets() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("global review")).unwrap();
        save(&global(&root), "deploy", &fm("deploy body")).unwrap();
        save(&project(&root, "ws-1"), "review", &fm("project review")).unwrap();
        // An asset rides along with its skill.
        fs::write(global(&root).join("deploy").join("notes.txt"), "asset").unwrap();

        let views = staged(&root, "ws-1", &[], false, &[]).unwrap();
        let skills = PathBuf::from(&views.dir);
        assert_eq!(skills, root.join("staging").join("ws-1").join("skills"));
        let review = fs::read_to_string(skills.join("review").join(SKILL_FILE)).unwrap();
        assert_eq!(review, fm("project review")); // project wins the clash
        assert_eq!(fs::read_to_string(skills.join("deploy").join("notes.txt")).unwrap(), "asset");
    }

    #[test]
    fn restaging_drops_deleted_skills() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        save(&global(&root), "deploy", &fm("x")).unwrap();
        let views = staged(&root, "ws-1", &[], false, &[]).unwrap();

        delete(&global(&root), "deploy").unwrap();
        staged(&root, "ws-1", &[], false, &[]).unwrap();
        let skills = PathBuf::from(&views.dir);
        assert!(skills.join("review").exists());
        assert!(!skills.join("deploy").exists());
    }

    #[test]
    fn empty_library_stages_nothing_and_clears_stale_views() {
        let (_tmp, root) = root();
        assert_eq!(staged(&root, "ws-1", &[], false, &[]), None);

        save(&project(&root, "ws-1"), "review", &fm("x")).unwrap();
        staged(&root, "ws-1", &[], false, &[]).unwrap();
        delete(&project(&root, "ws-1"), "review").unwrap();
        assert_eq!(staged(&root, "ws-1", &[], false, &[]), None);
        assert!(!root.join("staging").join("ws-1").exists());
    }

    /// The published view's folder, by identity: a swap puts another there.
    fn view_inode(root: &Path, project_id: &str) -> u64 {
        use std::os::unix::fs::MetadataExt;
        fs::metadata(root.join("staging").join(project_id).join("skills")).unwrap().ino()
    }

    #[test]
    fn an_unchanged_library_leaves_the_published_view_where_its_readers_are() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        staged(&root, "ws-1", &[], false, &[]).unwrap();
        let before = view_inode(&root, "ws-1");

        let again = staged(&root, "ws-1", &[], false, &[]).unwrap();
        assert_eq!(view_inode(&root, "ws-1"), before, "not swapped under a running CLI");
        assert_eq!(again.skills.len(), 1);
        assert!(!root.join("staging").join(".tmp-ws-1").exists(), "the build aside is gone");
    }

    #[test]
    fn a_short_view_gives_way_to_the_next_stage_that_sees_more() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        staged(&root, "ws-1", &[], false, &[]).unwrap();
        let short = view_inode(&root, "ws-1");

        save(&global(&root), "deploy", &fm("y")).unwrap();
        let whole = staged(&root, "ws-1", &[], false, &[]).unwrap();
        assert_ne!(view_inode(&root, "ws-1"), short);
        assert_eq!(whole.skills.len(), 2);
        assert!(PathBuf::from(&whole.dir).join("deploy").join(SKILL_FILE).exists());
    }

    #[test]
    fn a_view_changed_after_it_was_published_is_replaced() {
        // A CLI may write through its link into the view (codex's import
        // does): its fingerprint file then no longer says what it holds.
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        let views = staged(&root, "ws-1", &[], false, &[]).unwrap();
        let skills = PathBuf::from(&views.dir);
        fs::create_dir_all(skills.join("stray")).unwrap();
        fs::write(skills.join("stray").join(SKILL_FILE), fm("stray")).unwrap();

        staged(&root, "ws-1", &[], false, &[]).unwrap();
        assert!(!skills.join("stray").exists());
        assert!(skills.join("review").join(SKILL_FILE).exists());
    }

    #[test]
    fn concurrent_same_project_stagings_serialize_and_end_complete() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        let root = std::sync::Arc::new(root);
        // ONE lock instance shared by both threads — the app's managed state.
        let locks = SkillsLocks::default();
        for _ in 0..8 {
            let a = std::sync::Arc::clone(&root);
            let b = std::sync::Arc::clone(&root);
            let (la, lb) = (locks.clone(), locks.clone());
            let ta = std::thread::spawn(move || stage(&la, &open(), &a, VIEW_MAX, &NOTHING_BUT_THE_LIBRARY).unwrap().view.unwrap());
            let tb = std::thread::spawn(move || stage(&lb, &open(), &b, VIEW_MAX, &NOTHING_BUT_THE_LIBRARY).unwrap().view.unwrap());
            ta.join().unwrap();
            tb.join().unwrap();
            // Whatever the interleaving, the published staging is complete.
            let staged = root.join("staging").join("ws-1");
            assert!(staged.join("skills").join("review").join(SKILL_FILE).exists());
        }
    }

    /// Run `work` on another thread, returning once that thread is running
    /// and about to start it, with a channel answered when it is done.
    fn on_a_thread(work: impl FnOnce() + Send + 'static) -> std::sync::mpsc::Receiver<()> {
        let (done, finished) = std::sync::mpsc::channel();
        let (ready, started) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            ready.send(()).unwrap();
            work();
            done.send(()).unwrap();
        });
        started.recv().unwrap();
        finished
    }

    /// Long enough for an unheld stage or prune of a tiny tree to finish.
    const UNHELD: std::time::Duration = std::time::Duration::from_millis(300);

    #[test]
    fn a_held_view_is_not_swapped_until_its_reader_is_done() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("old")).unwrap();
        let locks = SkillsLocks::default();
        let skill = PathBuf::from(staged(&root, "ws-1", &[], false, &[]).unwrap().dir).join("review").join(SKILL_FILE);
        save(&global(&root), "review", &fm("new")).unwrap();
        let restaged = locks.holding("ws-1", || {
            let (root, locks) = (root.clone(), locks.clone());
            let restaged = on_a_thread(move || drop(stage(&locks, &open(), &root, VIEW_MAX, &NOTHING_BUT_THE_LIBRARY).unwrap()));
            assert!(restaged.recv_timeout(UNHELD).is_err(), "the stage ran while the view was held");
            assert_eq!(fs::read_to_string(&skill).unwrap(), fm("old"), "the view moved under its reader");
            restaged
        });
        restaged.recv().unwrap();
        assert_eq!(fs::read_to_string(&skill).unwrap(), fm("new"));
    }

    #[test]
    fn a_held_view_is_not_pruned_until_its_reader_is_done() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        let locks = SkillsLocks::default();
        let view = PathBuf::from(staged(&root, "ws-gone", &[], false, &[]).unwrap().dir);
        let pruned = locks.holding("ws-gone", || {
            let (root, locks) = (root.clone(), locks.clone());
            let pruned = on_a_thread(move || prune_views(&locks, &root, &[]).unwrap());
            assert!(pruned.recv_timeout(UNHELD).is_err(), "the prune ran while the view was held");
            assert!(view.join("review").join(SKILL_FILE).is_file(), "the view went under its reader");
            pruned
        });
        pruned.recv().unwrap();
        assert!(!view.exists());
    }

    #[test]
    fn only_a_published_view_is_a_view() {
        let staging = Path::new("/home/skills/staging");
        assert_eq!(view_project(staging, &staging.join("ws-1/skills")), Some("ws-1".into()));
        assert_eq!(view_project(staging, &staging.join("ws-1/skills/review/scripts")), Some("ws-1".into()));
        for path in [
            staging.join(".tmp-ws-1/skills"),
            staging.join(".old-ws-1/skills/review"),
            staging.join("ws-1"),
            staging.join("ws-1/other"),
            staging.to_path_buf(),
            PathBuf::from("/elsewhere/ws-1/skills"),
        ] {
            assert_eq!(view_project(staging, &path), None, "{}", path.display());
        }
    }

    #[test]
    fn an_unreadable_skill_is_skipped_not_fatal_matching_list() {
        let (_tmp, root) = root();
        save(&global(&root), "good", &fm("fine")).unwrap();
        save(&global(&root), "bad", &fm("x")).unwrap();
        fs::write(global(&root).join("bad").join(SKILL_FILE), [0xff, 0xfe, 0x00]).unwrap();

        let views = staged(&root, "ws-1", &[], false, &[]).unwrap();
        let skills = PathBuf::from(&views.dir);
        assert!(skills.join("good").exists());
        assert!(!skills.join("bad").exists());
        // list() treats the same file the same way — the two views agree.
        let listed = list(&root, &[]).unwrap();
        let names: Vec<&str> = listed.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["good"]);
    }

    #[test]
    fn copy_skips_write_atomics_transient_sibling() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        fs::write(global(&root).join("review").join("SKILL.md.tmp"), "torn").unwrap();

        let views = staged(&root, "ws-1", &[], false, &[]).unwrap();
        let skill = PathBuf::from(&views.dir).join("review");
        assert!(skill.join(SKILL_FILE).exists());
        assert!(!skill.join("SKILL.md.tmp").exists());
    }

    #[test]
    fn other_projects_skills_stay_out_of_a_staging() {
        let (_tmp, root) = root();
        save(&project(&root, "ws-1"), "mine", &fm("x")).unwrap();
        save(&project(&root, "ws-2"), "theirs", &fm("x")).unwrap();

        let views = staged(&root, "ws-1", &[], false, &[]).unwrap();
        let skills = PathBuf::from(&views.dir);
        assert!(skills.join("mine").exists());
        assert!(!skills.join("theirs").exists());
    }

    #[test]
    fn pruning_views_drops_dead_projects_and_spares_live_ones_and_the_library() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        save(&project(&root, "ws-dead"), "gone", &fm("x")).unwrap();
        staged(&root, "ws-live", &[], false, &[]).unwrap();
        staged(&root, "ws-dead", &[], false, &[]).unwrap();
        // A crash leftover of a dead project's build.
        fs::create_dir_all(root.join("staging").join(".tmp-ws-dead")).unwrap();

        prune_views(&SkillsLocks::default(), &root, &["ws-live".into()]).unwrap();

        assert!(root.join("staging").join("ws-live").exists());
        assert!(!root.join("staging").join("ws-dead").exists());
        assert!(!root.join("staging").join(".tmp-ws-dead").exists());
        // The library — user content, dead project or not — is untouched.
        assert!(project(&root, "ws-dead").join("gone").join(SKILL_FILE).exists());
    }

    #[test]
    fn forgetting_a_project_drops_its_staging_and_its_build_asides_and_no_other() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("x")).unwrap();
        save(&project(&root, "ws-closed"), "kept", &fm("x")).unwrap();
        staged(&root, "ws-closed", &[], false, &[]).unwrap();
        staged(&root, "ws-other", &[], false, &[]).unwrap();
        fs::create_dir_all(root.join("staging").join(".old-ws-closed")).unwrap();

        forget_views(&SkillsLocks::default(), &root, "ws-closed").unwrap();

        assert!(!root.join("staging").join("ws-closed").exists());
        assert!(!root.join("staging").join(".old-ws-closed").exists());
        assert!(root.join("staging").join("ws-other").exists());
        assert!(project(&root, "ws-closed").join("kept").join(SKILL_FILE).exists(), "the views alone: the library has its own step");
    }

    // ---- the bundled tier's integration gates ----

    fn tier_skill(name: &'static str, gated: bool) -> BundledSkill {
        BundledSkill {
            name,
            content: "---\ndescription: static tier content\n---\nbody\n",
            gate: gated.then_some(GateKey::Artifacts),
        }
    }

    #[test]
    fn a_gated_tier_stages_only_while_claimed_and_never_shadows_the_library() {
        let (_tmp, root) = root();
        save(&global(&root), "alpha", &fm("alpha body")).unwrap();
        // Same-name day-one case: a user skill AND the bundled one.
        save(&global(&root), "bundled-one", &fm("user shadows this")).unwrap();
        let tier = [tier_skill("bundled-one", true), tier_skill("only-tier", true)];

        // CLAIMED: the tier materializes; the same-name library row WINS
        // (the merge order — tier first, library retains over it).
        let views = staged(&root, "ws-1", &tier, true, &[]).unwrap();
        let shadowed =
            fs::read_to_string(Path::new(&views.dir).join("bundled-one").join(SKILL_FILE)).unwrap();
        assert!(shadowed.contains("user shadows this"), "library wins: {shadowed}");
        assert!(
            Path::new(&views.dir).join("only-tier").join(SKILL_FILE).exists(),
            "the tier materializes while claimed"
        );

        // UNCLAIMED: the gated tier is absent entirely — no advice for tools
        // that are off.
        let views_off = staged(&root, "ws-1", &tier, false, &[]).unwrap();
        assert!(
            !Path::new(&views_off.dir).join("only-tier").exists(),
            "gated tier absent while unclaimed"
        );
        // The user's library skill still stages (the tier's gate is not
        // the library's).
        assert!(Path::new(&views_off.dir).join("alpha").join(SKILL_FILE).exists());
    }

    #[test]
    fn an_ungated_tier_stages_without_the_claim() {
        let (_tmp, root) = root();
        let tier = [tier_skill("always", false)];
        let views = staged(&root, "ws-1", &tier, false, &[]).unwrap();
        assert!(Path::new(&views.dir).join("always").join(SKILL_FILE).exists());
    }

    #[test]
    fn an_empty_library_with_a_claimed_tier_still_stages() {
        // "Is there anything to stage" counts the GATED tier — an empty
        // library with a claimed tier still hands it out.
        let (_tmp, root) = root();
        let tier = [tier_skill("solo", true)];
        let views = staged(&root, "ws-1", &tier, true, &[]).unwrap();
        assert!(
            Path::new(&views.dir).join("solo").join(SKILL_FILE).exists(),
            "claimed tier alone keeps the staging"
        );

        // And the flip side: empty library + UNCLAIMED tier = nothing.
        assert!(staged(&root, "ws-1", &tier, false, &[]).is_none());
    }

    // ---- the collection guard's own gates ----
    // The incident, pinned: a library file with no usable description
    // must not stage ANYWHERE, and must not shadow the tier's valid
    // same-name skill. WHICH rows have none is the host's codec's
    // judgement, handed over as `excluded`; what this side owns is
    // skipping them before the merge.

    fn excluded(scope: &str, project_id: Option<&str>, name: &str) -> ExcludedSource {
        ExcludedSource {
            scope: scope.to_string(),
            project_id: project_id.map(str::to_string),
            name: name.to_string(),
        }
    }

    #[test]
    fn an_excluded_library_row_is_skipped_and_the_tier_stages_under_the_name() {
        // The residue case VERBATIM: garbage global 'artifacts' beside the
        // valid bundled one. Collection-side skipping means the garbage is
        // never gathered — the bundled skill stages; a materialization-side
        // skip would have retained the garbage over the tier first, leaving
        // BOTH dead.
        let (_tmp, root) = root();
        fs::create_dir_all(global(&root).join("artifacts")).unwrap();
        fs::write(global(&root).join("artifacts").join(SKILL_FILE), "user's own copy").unwrap();
        let tier = [tier_skill("artifacts", true)];

        let views = staged(&root, "ws-1", &tier, true, &[excluded("global", None, "artifacts")]).unwrap();
        let staged_text =
            fs::read_to_string(Path::new(&views.dir).join("artifacts").join(SKILL_FILE)).unwrap();
        assert!(
            staged_text.contains("static tier content"),
            "the bundled skill stages under the shadowed name: {staged_text}"
        );
        // The text handed to plugins is the same winning skill.
        assert_eq!(views.skills[0].content, staged_text);
    }

    #[test]
    fn an_excluded_bundled_entry_is_skipped_not_staged() {
        // Symmetry: first-party content CAN ship broken (a bad include!
        // edit) — the guard holds both arms. The host's bundledContent
        // suite keeps this arm theoretical by failing at test time.
        let (_tmp, root) = root();
        let tier = [
            BundledSkill { name: "broken", content: "no frontmatter at all", gate: None },
            tier_skill("whole", false),
        ];
        let views = staged(&root, "ws-1", &tier, false, &[excluded("bundled", None, "broken")]).unwrap();
        let skills = Path::new(&views.dir);
        assert!(!skills.join("broken").exists(), "broken tier row skipped");
        assert!(skills.join("whole").exists(), "valid neighbor still stages");
    }

    #[test]
    fn an_excluded_project_row_falls_back_to_the_global_one_and_names_only_its_scope() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("global review")).unwrap();
        save(&project(&root, "ws-1"), "review", &fm("project review")).unwrap();
        save(&global(&root), "other", &fm("other")).unwrap();
        let excluded_rows = [
            excluded("project", Some("ws-1"), "review"),
            // Another project's row of the same name says nothing here,
            // and a global exclusion of a different name touches nothing.
            excluded("project", Some("ws-2"), "other"),
        ];
        let views = staged(&root, "ws-1", &[], false, &excluded_rows).unwrap();
        let review = fs::read_to_string(Path::new(&views.dir).join("review").join(SKILL_FILE)).unwrap();
        assert!(review.contains("global review"), "the global row stages: {review}");
        assert!(Path::new(&views.dir).join("other").exists());
    }

    #[test]
    fn the_staging_hands_out_each_skill_as_text_by_name_beside_the_bare_view() {
        let (_tmp, root) = root();
        save(&global(&root), "zeta", &fm("last")).unwrap();
        save(&global(&root), "alpha", &fm("first")).unwrap();
        let tier = [tier_skill("middle", false)];
        let views = staged(&root, "ws-1", &tier, false, &[]).unwrap();
        let names: Vec<&str> = views.skills.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "middle", "zeta"]);
        for skill in &views.skills {
            let on_disk = fs::read_to_string(Path::new(&views.dir).join(&skill.name).join(SKILL_FILE)).unwrap();
            assert_eq!(skill.content, on_disk, "{}: the text is the staged bytes", skill.name);
        }
    }

    #[test]
    fn the_list_still_shows_a_row_the_guard_skipped() {
        // The divergence is DELIBERATE and pinned so nobody "fixes" it:
        // list = what is on disk (fixable in the editor), staging = what is
        // handed out. A hidden broken row is unfixable.
        let (_tmp, root) = root();
        fs::create_dir_all(global(&root).join("broken")).unwrap();
        fs::write(global(&root).join("broken").join(SKILL_FILE), "no frontmatter").unwrap();
        save(&global(&root), "fine", &fm("fine body")).unwrap();

        let listed = list(&root, &[]).unwrap();
        let mut names: Vec<&str> = listed.iter().map(|s| s.name.as_str()).collect();
        names.sort();
        assert_eq!(names, vec!["broken", "fine"]);
    }

    // ---- what fits, and what is said ----

    fn answer(root: &Path) -> StagingAnswer {
        answer_within(root, VIEW_MAX)
    }

    fn answer_within(root: &Path, most: Allowance) -> StagingAnswer {
        stage(&SkillsLocks::default(), &open(), root, most, &NOTHING_BUT_THE_LIBRARY).unwrap()
    }

    /// A view few files fill, for what happens at its limit: ten entries a
    /// skill.
    const SMALL: Allowance = Allowance { entries: 80, bytes: VIEW_MAX.bytes };

    #[test]
    fn a_view_as_large_as_the_app_s_may_be_is_never_refused_a_copy() {
        let one_copy = Allowance { entries: crate::fs_beneath::COPY_MAX_ENTRIES, bytes: crate::fs_beneath::COPY_MAX_BYTES };
        assert!(one_copy.covers(VIEW_MAX));
    }

    fn trim(scope: &'static str, skill: &str, kind: TrimKind) -> StagingTrim {
        StagingTrim::of(scope, skill, kind)
    }

    /// A skill whose files take exactly what one skill of a [`SMALL`] view may
    /// carry.
    fn full_skill(scope: &Path, name: &str) {
        skill_of(scope, name, SMALL.one_skill().entries);
    }

    /// A skill of `entries` entries, its folder and SKILL.md among them.
    fn skill_of(scope: &Path, name: &str, entries: usize) {
        save(scope, name, &fm(name)).unwrap();
        let files = scope.join(name).join("files");
        fs::create_dir(&files).unwrap();
        for n in 0..entries - 3 {
            fs::File::create(files.join(n.to_string())).unwrap();
        }
    }

    /// Every directory and file under `dir`, the way a copy counts them.
    fn entries_under(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                1 + if entry.file_type().unwrap().is_dir() { entries_under(&entry.path()) } else { 0 }
            })
            .sum()
    }

    #[test]
    fn a_view_at_its_limit_is_staged_whole() {
        // Skills at their own limit, the last one entry short to leave the
        // fingerprint its place, fill a view to exactly what it may
        // hold: nothing is trimmed.
        let (_tmp, root) = root();
        for n in 1..=7 {
            full_skill(&global(&root), &format!("skill-{n}"));
        }
        skill_of(&global(&root), "skill-8", SMALL.one_skill().entries - FINGERPRINT_COST.entries);
        let staged = answer_within(&root, SMALL);
        assert_eq!(staged.trims, vec![]);
        let view = PathBuf::from(staged.view.unwrap().dir);
        assert_eq!(entries_under(&view), SMALL.entries);
    }

    #[test]
    fn the_fingerprint_has_its_place_before_any_skill() {
        // Eight skills at their own limit are one entry more than a view
        // leaves them beside its fingerprint: the last by name goes bare.
        let (_tmp, root) = root();
        for n in 1..=8 {
            full_skill(&global(&root), &format!("skill-{n}"));
        }
        let staged = answer_within(&root, SMALL);
        assert_eq!(staged.trims, vec![trim("global", "skill-8", TrimKind::NoRoom)]);
        let view = PathBuf::from(staged.view.unwrap().dir);
        assert!(entries_under(&view) <= SMALL.entries);
    }

    #[test]
    fn a_staged_view_says_what_it_holds_inside_it() {
        let (_tmp, root) = root();
        save(&global(&root), "review", &fm("review")).unwrap();
        fs::write(global(&root).join("review").join("notes.txt"), "notes").unwrap();

        let view = PathBuf::from(answer(&root).view.unwrap().dir);
        let said = fs::read_to_string(view.join(FINGERPRINT_FILE)).unwrap();
        assert_eq!(said, fingerprint::of_view(&view).unwrap());

        // Staged again from the same library: the same words.
        let again = PathBuf::from(answer(&root).view.unwrap().dir);
        assert_eq!(fs::read_to_string(again.join(FINGERPRINT_FILE)).unwrap(), said);

        // A file beside a SKILL.md edited: other words.
        fs::write(global(&root).join("review").join("notes.txt"), "Notes").unwrap();
        let edited = PathBuf::from(answer(&root).view.unwrap().dir);
        assert_ne!(fs::read_to_string(edited.join(FINGERPRINT_FILE)).unwrap(), said);
    }

    #[test]
    fn room_for_files_goes_in_name_order_and_the_ones_it_runs_out_on_go_bare_said_once() {
        // Every skill's place is reserved first, so the late `z-small` still
        // gets its file; the full skills past the room in NAME order — not in
        // the order the scopes were read, project after global — go bare,
        // and are one line: the first of them, and how many.
        let (_tmp, root) = root();
        full_skill(&project(&root, "ws-1"), "a-project");
        for n in 1..=9 {
            full_skill(&global(&root), &format!("g-{n}"));
        }
        save(&global(&root), "z-small", &fm("small")).unwrap();
        fs::write(global(&root).join("z-small").join("notes.txt"), "kept").unwrap();

        let staged = answer_within(&root, SMALL);

        assert_eq!(staged.trims, vec![StagingTrim { count: 3, ..trim("global", "g-7", TrimKind::NoRoom) }]);
        let view = PathBuf::from(staged.view.unwrap().dir);
        assert!(view.join("a-project").join("files").is_dir(), "the first in name order keeps its files");
        assert!(view.join("g-6").join("files").is_dir());
        for bare in ["g-7", "g-8", "g-9"] {
            assert!(!view.join(bare).join("files").exists(), "{bare}: the room ran out, it goes bare");
            assert!(view.join(bare).join(SKILL_FILE).is_file());
        }
        assert_eq!(fs::read_to_string(view.join("z-small").join("notes.txt")).unwrap(), "kept");
    }

    #[test]
    fn a_skill_larger_than_one_may_be_goes_as_its_skill_file_and_its_neighbours_keep_theirs() {
        let (_tmp, root) = root();
        save(&global(&root), "huge", &fm("huge")).unwrap();
        fs::File::create(global(&root).join("huge").join("data.bin")).unwrap().set_len(VIEW_MAX.one_skill().bytes).unwrap();
        save(&global(&root), "small", &fm("small")).unwrap();
        fs::write(global(&root).join("small").join("notes.txt"), "kept").unwrap();

        let staged = answer(&root);

        assert_eq!(staged.trims, vec![trim("global", "huge", TrimKind::TooLarge)]);
        let view = PathBuf::from(staged.view.unwrap().dir);
        assert_eq!(fs::read_to_string(view.join("huge").join(SKILL_FILE)).unwrap(), fm("huge"));
        assert!(!view.join("huge").join("data.bin").exists());
        assert_eq!(fs::read_to_string(view.join("small").join("notes.txt")).unwrap(), "kept");
    }

    #[test]
    fn skills_with_no_room_even_for_their_skill_file_are_omitted_and_said_once() {
        // Bare skills past a view's limit cannot all have a place beside its
        // fingerprint: the ones past the view's limit, in name order, are not
        // handed at all — never handed a truncated SKILL.md — and are one line
        // with how many.
        let room = SMALL.less(FINGERPRINT_COST);
        let fits = room.entries / 2;
        let skills: Vec<(String, Source)> =
            (0..fits + 3).map(|n| (format!("s{n:05}"), Source::Bundled("x"))).collect();
        let mut trims = Vec::new();
        let (placed, left) = reserve(skills, SMALL, &mut trims);
        assert_eq!(placed.len(), fits);
        assert_eq!(left.entries, room.entries % 2);
        assert_eq!(trims, vec![StagingTrim { count: 3, ..trim("bundled", &format!("s{fits:05}"), TrimKind::Omitted) }]);
    }

    #[test]
    fn what_a_copy_left_out_of_a_skill_is_said_once_per_kind_with_the_first_path() {
        let (tmp, root) = root();
        save(&global(&root), "review", &fm("review")).unwrap();
        let skill = global(&root).join("review");
        std::os::unix::fs::symlink(tmp.path(), skill.join("a-out")).unwrap();
        std::os::unix::fs::symlink("/etc", skill.join("b-out")).unwrap();
        std::os::unix::fs::symlink("nowhere", skill.join("dangling")).unwrap();

        let staged = answer(&root);

        assert_eq!(
            staged.trims,
            vec![
                StagingTrim { path: Some("a-out".into()), count: 2, ..trim("global", "review", TrimKind::LinkOut) },
                StagingTrim { path: Some("dangling".into()), ..trim("global", "review", TrimKind::LinkDangles) },
            ]
        );
        // The skill itself is handed out, without what was left out of it.
        let view = PathBuf::from(staged.view.unwrap().dir);
        assert!(view.join("review").join(SKILL_FILE).is_file());
        assert!(!view.join("review").join("a-out").exists());
    }

    #[test]
    fn a_skill_file_that_is_a_fifo_neither_hangs_the_list_nor_the_stage() {
        let (_tmp, root) = root();
        save(&global(&root), "fine", &fm("fine")).unwrap();
        let piped = global(&root).join("piped");
        fs::create_dir_all(&piped).unwrap();
        let fifo = std::ffi::CString::new(piped.join(SKILL_FILE).as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path alive for the call.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);

        let (done, finished) = std::sync::mpsc::channel();
        let at = root.clone();
        std::thread::spawn(move || done.send((list(&at, &[]).unwrap(), answer(&at))).unwrap());
        let (listed, staged) = finished.recv_timeout(std::time::Duration::from_secs(5)).expect("a FIFO hung the read");

        assert_eq!(listed.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["fine"]);
        assert_eq!(staged.trims, vec![trim("global", "piped", TrimKind::SkillFileUnreadable)]);
        let names: Vec<String> = staged.view.unwrap().skills.into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["fine"]);
    }

    #[test]
    fn a_skill_whose_name_the_view_holds_already_is_said_and_the_view_still_stages() {
        // A global skill and a project one differing in case alone are two
        // skills to the library and one folder to a volume that folds case:
        // the first by name keeps it, the other is said.
        let (_tmp, root) = root();
        save(&global(&root), "Review", &fm("upper")).unwrap();
        save(&project(&root, "ws-1"), "review", &fm("lower")).unwrap();
        save(&global(&root), "other", &fm("other")).unwrap();
        fs::write(root.join("probe"), "").unwrap();
        let folds_case = root.join("PROBE").exists();

        let staged = answer(&root);

        let view = staged.view.unwrap();
        let names: Vec<String> = view.skills.iter().map(|s| s.name.clone()).collect();
        if !folds_case {
            assert_eq!(staged.trims, vec![]);
            assert_eq!(names, ["Review", "other", "review"]);
            return;
        }
        assert_eq!(staged.trims, vec![trim("project", "review", TrimKind::SkillNameTaken)]);
        assert_eq!(names, ["Review", "other"]);
        assert_eq!(fs::read_to_string(Path::new(&view.dir).join("Review").join(SKILL_FILE)).unwrap(), fm("upper"));
    }

    #[test]
    fn the_answer_on_the_wire_is_the_shape_the_webview_reads() {
        let answer = StagingAnswer {
            view: Some(SkillStagingDto { dir: "/v".into(), skills: vec![StagedSkill { name: "a".into(), content: "c".into() }] }),
            trims: vec![
                StagingTrim { path: Some("lib/x".into()), count: 2, ..trim("project", "a", TrimKind::LinkOut) },
                trim("global", "b", TrimKind::SkillFileUnreadable),
                trim("global", "c", TrimKind::TooLarge),
                trim("global", "d", TrimKind::NoRoom),
                trim("project", "e", TrimKind::SkillNameTaken),
                StagingTrim { path: Some("F.md".into()), ..trim("global", "f", TrimKind::NameTaken) },
                StagingTrim { path: Some("g/h".into()), ..trim("global", "g", TrimKind::PathTooLong) },
            ],
        };
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            serde_json::json!({
                "view": { "dir": "/v", "skills": [{ "name": "a", "content": "c" }] },
                "trims": [
                    { "scope": "project", "skill": "a", "kind": "link-out", "path": "lib/x", "count": 2 },
                    { "scope": "global", "skill": "b", "kind": "skill-file-unreadable", "path": null, "count": 1 },
                    { "scope": "global", "skill": "c", "kind": "too-large", "path": null, "count": 1 },
                    { "scope": "global", "skill": "d", "kind": "no-room", "path": null, "count": 1 },
                    { "scope": "project", "skill": "e", "kind": "skill-name-taken", "path": null, "count": 1 },
                    { "scope": "global", "skill": "f", "kind": "name-taken", "path": "F.md", "count": 1 },
                    { "scope": "global", "skill": "g", "kind": "path-too-long", "path": "g/h", "count": 1 },
                ],
            })
        );
        let empty = StagingAnswer { view: None, trims: vec![] };
        assert_eq!(serde_json::to_value(&empty).unwrap(), serde_json::json!({ "view": null, "trims": [] }));
    }

    #[test]
    fn a_project_library_skill_shadows_the_tier_in_its_project() {
        // The full precedence: library-project > library-global > bundled. Here
        // the project row must beat the bundled one (the tier enters first, project
        // retains last).
        let (_tmp, root) = root();
        save(&project(&root, "ws-1"), "only-tier", &fm("project wins")).unwrap();
        let tier = [tier_skill("only-tier", true)];
        let views = staged(&root, "ws-1", &tier, true, &[]).unwrap();
        let staged_text =
            fs::read_to_string(Path::new(&views.dir).join("only-tier").join(SKILL_FILE)).unwrap();
        assert!(staged_text.contains("project wins"), "the project library row wins: {staged_text}");
    }
}
