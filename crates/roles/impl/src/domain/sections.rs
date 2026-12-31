//! Which sections of standing instructions a member is told, and in what
//! order: chosen by the powers its role grants, never by its address — a
//! role of the user's own may sit at the head's and grant nothing. Codes
//! alone; the page has the words.

use serde::Serialize;
use ts_rs::TS;

use super::role::{Capability, Grants, RoleTexts};

/// One section of what a member is told of its role for as long as it holds
/// it. Who is on the team, who hands out work and who runs the board are no
/// part of it: they change while the role stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[ts(export, export_to = "roles/")]
pub enum Section {
    /// The role's own charter.
    Charter,
    /// What a team is, and whose word counts.
    Team,
    /// How to write and to read mail; `task` when it may send a letter of
    /// that kind.
    Mail { task: bool },
    /// How to keep its own tasks on the board.
    Board,
    /// How to run the board.
    ManageBoard,
    /// How to hand out work; `board` when it runs the board too, and so puts
    /// a task there itself.
    AssignWork { board: bool },
    ManageRoster,
    CreateRoles,
    ManageAgents,
}

/// What a holder of a role that grants `grants` is told.
pub fn sections_of(grants: &Grants) -> Vec<Section> {
    let task = grants.may(Capability::AssignWork);
    let board = grants.may(Capability::ManageBoard);
    let powers = [
        (Capability::ManageBoard, Section::ManageBoard),
        (Capability::AssignWork, Section::AssignWork { board }),
        (Capability::ManageRoster, Section::ManageRoster),
        (Capability::CreateRoles, Section::CreateRoles),
        (Capability::ManageAgents, Section::ManageAgents),
    ];
    let granted = powers.into_iter().filter(|(power, _)| grants.may(*power)).map(|(_, section)| section);
    [Section::Charter, Section::Team, Section::Mail { task }, Section::Board].into_iter().chain(granted).collect()
}

/// What a member is told whose role the catalog cannot account for: what
/// everyone is, with no charter to tell and no power.
pub fn sections_without_role() -> Vec<Section> {
    sections_of(&Grants::NONE).into_iter().filter(|section| *section != Section::Charter).collect()
}

/// What the holder of a role still being typed would be told, were it saved
/// as it stands: its sections, and its charter as a save would split it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "roles/")]
pub struct DraftInstructions {
    pub sections: Vec<Section>,
    pub charter: Vec<String>,
    pub core_lines: usize,
}

/// The instructions of a draft whose charter is typed as `core` and
/// `details` and which grants `grants`. Judges nothing: a draft with no
/// label yet, which no save would take, is still shown.
pub fn draft_instructions(core: &str, details: &str, grants: &Grants) -> DraftInstructions {
    let RoleTexts { charter, core_lines, .. } = RoleTexts::typed("", "", core, details);
    DraftInstructions { sections: sections_of(grants), charter, core_lines }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMON: [Section; 4] = [Section::Charter, Section::Team, Section::Mail { task: false }, Section::Board];

    fn told(capabilities: &[Capability]) -> Vec<Section> {
        sections_of(&capabilities.iter().copied().collect())
    }

    #[test]
    fn everyone_is_told_the_common_sections_and_each_power_adds_its_own() {
        assert_eq!(told(&[]), COMMON);
        for (power, section) in [
            (Capability::ManageBoard, Section::ManageBoard),
            (Capability::ManageRoster, Section::ManageRoster),
            (Capability::CreateRoles, Section::CreateRoles),
            (Capability::ManageAgents, Section::ManageAgents),
        ] {
            assert_eq!(told(&[power]), [&COMMON[..], &[section]].concat(), "{power:?}");
        }
        assert_eq!(sections_without_role(), COMMON[1..]);
    }

    #[test]
    fn a_draft_is_told_as_the_role_a_save_would_make_of_it() {
        let grants: Grants = [Capability::ManageBoard].into_iter().collect();
        let draft = draft_instructions(" You RUN it. \n\n", "\nAsk first.\n  You do not ship.", &grants);
        assert_eq!(draft.charter, ["You RUN it.", "Ask first.", "You do not ship."]);
        assert_eq!((draft.core_lines, draft.sections), (1, sections_of(&grants)));
        // Nothing typed yet is a draft too.
        assert_eq!(draft_instructions("", " \n", &Grants::NONE), DraftInstructions { sections: COMMON.to_vec(), charter: vec![], core_lines: 0 });
    }

    #[test]
    fn handing_out_work_opens_the_task_letter_and_says_whether_the_board_is_its_own() {
        let common = [Section::Charter, Section::Team, Section::Mail { task: true }, Section::Board];
        assert_eq!(told(&[Capability::AssignWork]), [&common[..], &[Section::AssignWork { board: false }]].concat());
        let every = [Capability::ManageAgents, Capability::CreateRoles, Capability::ManageRoster, Capability::AssignWork, Capability::ManageBoard];
        let powers = [Section::ManageBoard, Section::AssignWork { board: true }, Section::ManageRoster, Section::CreateRoles, Section::ManageAgents];
        assert_eq!(told(&every), [&common[..], &powers].concat());
    }
}
