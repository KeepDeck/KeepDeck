//! The role catalog's doors for the page: its catalog told down a channel,
//! a change asked as a person typed it, a team's seats judged — who may join
//! it, at which seat, and which seat a member takes when its role changes —
//! and whether whoever asks may start an agent, or control one. The catalog — its
//! machine, its folder `<keepdeck home>/roles`, every rule — is
//! `keepdeck-roles`; these decode, call it, and encode. A team is given as
//! its facts: the seats its members hold.

use std::sync::Arc;

use keepdeck_lifecycle_api::{PaneId, SessionId};
use keepdeck_roles::domain::session::{Coverage, Delivery, Event};
use keepdeck_roles::infrastructure::sessions::RoleSessions;
use keepdeck_roles::domain::address::{self, AddressBook, Reach, Resolved, Sender};
use keepdeck_roles::domain::machine::{Caller, ChangeForm, CommandForm, Preview, RoleCatalog};
use keepdeck_roles::domain::role::{Grants, Place, Role};
use keepdeck_roles::domain::roster::{self, Admission, ControlRefusal, Manager, Onto, OpenRole, Reassignment, Seat, Seating, SpawnRefusal};
use keepdeck_roles::domain::sections::{draft_instructions, DraftInstructions};
use keepdeck_roles::infrastructure::publisher::CatalogSink;
use keepdeck_roles::infrastructure::reader::{self, Judged};
use keepdeck_roles::infrastructure::{Asked, Catalog, CommandAsked};
use tauri::ipc::Channel;
use tauri::State;

use crate::asker::Asker;

/// The role catalog of this run — none with no KeepDeck home to hold it,
/// which a running app always has: it leaves before setup without one.
pub struct RolesState {
    catalog: Option<Catalog>,
    sessions: Arc<RoleSessions>,
}

impl RolesState {
    /// The catalog of this run, reading its folder at once. Call where a
    /// tokio runtime is entered.
    pub fn start() -> RolesState {
        RolesState {
            catalog: crate::paths::keepdeck_home().map(|home| Catalog::start_at(&home.join("roles"))),
            sessions: Arc::default(),
        }
    }

    pub fn on_terminal_over(&self) -> impl Fn(SessionId) + Send + 'static {
        let sessions = self.sessions.clone();
        move |id| sessions.ended(id.0)
    }
}

/// One observation or acknowledgement for a particular terminal.
#[tauri::command]
pub fn roles_session(
    state: State<RolesState>,
    terminals: State<crate::session_machine::SessionMachine>,
    pane: PaneId,
    terminal: SessionId,
    coverage: Coverage,
    event: Event,
) -> Option<Delivery> {
    let rows = terminals.machine.state();
    let installed = match &event {
        Event::Bound { conversation } | Event::Observe { conversation: Some(conversation), can_deliver: true, .. } =>
            crate::service_client::role_installed(pane, terminal, conversation),
        _ => false,
    };
    state.sessions.send(terminal.0, || {
        rows.borrow().value.live_tag(terminal.0).and_then(|tag| tag.owner.pane()) == Some(pane)
    }, coverage, event, installed)
}

/// The page's end of the catalog's channel. A page gone is no failure: the
/// next page subscribes anew.
struct PageChannel(Channel<RoleCatalog>);

impl CatalogSink for PageChannel {
    fn send(&self, catalog: RoleCatalog) {
        let _ = self.0.send(catalog);
    }
}

/// The page's channel for the catalog: told it as it stands, once the
/// folder was read, and every change of it.
#[tauri::command]
pub fn roles_subscribe(state: State<RolesState>, on_catalog: Channel<RoleCatalog>) {
    if let Some(catalog) = &state.catalog {
        catalog.subscribe(Arc::new(PageChannel(on_catalog)));
    }
}

/// A change of the role files, answered once it is written and read back.
/// The page's door is the person's: Settings.
#[tauri::command]
pub async fn roles_change(state: State<'_, RolesState>, change: ChangeForm) -> Result<Asked, ()> {
    Ok(match &state.catalog {
        Some(catalog) => catalog.ask(Caller::Person, change).await,
        None => Asked::NotSent,
    })
}

/// A role made as a command's arguments say it, asked by `asker` — an agent
/// by its seat, beside `held`, the seats every pane on the deck holds, whose
/// roles it may not make again — answered once it is written and read
/// back, or refused; a fault of its arguments before anything is asked.
#[tauri::command]
pub async fn roles_create(state: State<'_, RolesState>, asker: Asker, held: Vec<Seat>, form: CommandForm) -> Result<CommandAsked, ()> {
    let caller = match asker {
        Asker::User => Caller::Person,
        Asker::Agent { seat, .. } => Caller::Agent { seat, held },
    };
    Ok(match &state.catalog {
        Some(catalog) => catalog.create(caller, form).await,
        None => CommandAsked::without_catalog(form),
    })
}

/// Who `to` names for `sender`, as far as `reach` goes, on the deck as
/// `book` says it: a pane, or why none. No catalog is asked: an address is
/// a seat, compared as it is held.
#[tauri::command]
pub fn roles_resolve(book: AddressBook, sender: Sender, to: String, reach: Reach) -> Resolved {
    address::resolve(&book, &sender, &to, reach)
}

/// `judgement` against the catalog as it stands — the roles the page is
/// told with no catalog this run.
async fn judged<T>(state: &RolesState, judgement: impl FnOnce(&[Role]) -> T) -> Judged<T> {
    match &state.catalog {
        Some(catalog) => catalog.judge(judgement).await,
        None => reader::without_catalog(judgement),
    }
}

/// What the role on `seat` grants as the catalog stands — waiting for its
/// first read, as every judgement of it does. The board's doors ask it of
/// the agent that calls them.
pub(crate) async fn grants_of(state: &RolesState, seat: &Seat) -> Grants {
    judged(state, |roles| roster::seat_grants(roles, seat)).await.verdict
}

/// Members asked onto a team holding `held`, together and in order: every
/// seat they take, or the first refusal.
#[tauri::command]
pub async fn roles_admit(state: State<'_, RolesState>, held: Vec<Seat>, asks: Vec<Option<String>>) -> Result<Judged<Seating>, ()> {
    Ok(judged(&state, |roles| roster::admit_all(roles, &held, &asks)).await)
}

/// The seat a member moved onto a team holding `held` keeps.
#[tauri::command]
pub async fn roles_carry(state: State<'_, RolesState>, held: Vec<Seat>, seat: Seat) -> Result<Judged<Admission>, ()> {
    Ok(judged(&state, |roles| roster::carry(roles, &held, &seat)).await)
}

/// The roles a team holding `held` takes its next member under.
#[tauri::command]
pub async fn roles_open(state: State<'_, RolesState>, held: Vec<Seat>) -> Result<Judged<Vec<OpenRole>>, ()> {
    Ok(judged(&state, |roles| roster::open_to(roles, &held)).await)
}

/// Who runs the board of a team holding `held`, whoever is spoken to first.
#[tauri::command]
pub async fn roles_board_runners(state: State<'_, RolesState>, held: Vec<Seat>) -> Result<Judged<Vec<Seat>>, ()> {
    Ok(judged(&state, |roles| roster::board_runners(roles, &held)).await)
}

/// What a role made under `label` at `place` would come to, as the folder
/// stands: the id and pseudonym it would take, or the create's refusal —
/// nothing with no catalog this run.
#[tauri::command]
pub async fn roles_preview(state: State<'_, RolesState>, label: String, place: Place) -> Result<Judged<Preview>, ()> {
    Ok(match &state.catalog {
        Some(catalog) => catalog.preview(&label, &place).await,
        None => reader::without_catalog(|_| Preview::NotRunning),
    })
}

/// What the holder of a role typed so would be told, were it saved: a fact
/// of the draft alone, so no catalog is asked.
#[tauri::command]
pub fn roles_instructions(core: String, details: String, grants: Grants) -> DraftInstructions {
    draft_instructions(&core, &details, &grants)
}

/// The seat a member at `current` takes when `caller`, a member of its team,
/// changes its role to `asked` — the rest of its team holding `others` — or
/// why not, the caller's powers among it.
#[tauri::command]
pub async fn roles_reassign(state: State<'_, RolesState>, caller: Seat, others: Vec<Seat>, current: Seat, asked: String) -> Result<Judged<Reassignment>, ()> {
    Ok(judged(&state, |roles| roster::reassign(roles, &caller, &others, &current, &asked)).await)
}

/// Whether `asker` may start an agent under `role` onto the team `onto`,
/// which holds `held` — as the first of a new team, for none: the refusal,
/// or none when it may. Every door an agent can start one through asks it
/// before the lifecycle is asked; the person's dialog does not, as the
/// person starts any.
#[tauri::command]
pub async fn roles_spawn(state: State<'_, RolesState>, asker: Asker, onto: Option<String>, held: Vec<Seat>, role: String) -> Result<Judged<Option<SpawnRefusal>>, ()> {
    Ok(judged(&state, |roles| {
        let onto = onto.as_deref().map_or(Onto::NewTeam, |team| Onto::Team { team, held: &held });
        roster::judge_spawn(roles, manager_of(&asker), onto, &role)
    })
    .await)
}

/// Whether `asker` may control `team` and the agents on it: the refusal, or
/// none when it may. Every command an agent can control one through asks it
/// first; the person's own controls do not.
#[tauri::command]
pub async fn roles_control(state: State<'_, RolesState>, asker: Asker, team: String) -> Result<Judged<Option<ControlRefusal>>, ()> {
    Ok(judged(&state, |roles| roster::judge_control(roles, manager_of(&asker), &team)).await)
}

fn manager_of(asker: &Asker) -> Manager<'_> {
    match asker {
        Asker::User => Manager::Person,
        Asker::Agent { seat, team_id } => Manager::Agent { seat, team: team_id },
    }
}

#[cfg(test)]
mod tests {
    /// The two features meet here, so here their words are held apart: the
    /// board signs the person with a name no role may take, or a role of
    /// that id would be read as the person.
    #[test]
    fn no_role_takes_the_name_the_board_signs_the_person_with() {
        assert!(keepdeck_roles::domain::check::RESERVED.contains(&keepdeck_tasks::domain::model::USER_NAME));
    }

    /// Nor the word an agent writes for nobody: a role of that id would
    /// have its tasks read as the pool's.
    #[test]
    fn no_role_takes_the_word_for_nobody() {
        assert!(keepdeck_roles::domain::check::RESERVED.contains(&keepdeck_tasks::domain::model::POOL));
    }

    /// Nor the word a pane's id says before its number: a holder seated at
    /// `pane-N` would read as a pane's id wherever the deck names a pane.
    #[test]
    fn no_role_takes_the_word_a_pane_s_id_is_written_with() {
        let printed = keepdeck_lifecycle::domain::ids::PaneId(7).to_string();
        let (word, number) = printed.rsplit_once('-').expect("a pane's id numbers it after a dash");
        assert_eq!(number, "7");
        assert!(keepdeck_roles::domain::check::RESERVED.contains(&word), "{word}");
    }
}
