//! The role files' doors for the page, through the role folder of
//! `keepdeck-roles` — the one place that reads and writes
//! `<keepdeck_home>/roles/<id>.json`. What the bytes MEAN is still judged
//! on the page (`src/domain/mail/catalog.ts`) until the page reads the
//! catalog's machine; these doors move bytes and nothing more.

use keepdeck_roles::domain::machine::RoleFolder;
use keepdeck_roles::infrastructure::folder::RoleDir;

/// One stored role on the wire: the id its file NAME carries — so a record
/// cannot disagree with its own address — and the raw JSON content, parsed
/// and judged on the TS side.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleFileDto {
    pub id: String,
    pub content: String,
}

/// Every stored role, ids alphabetical — a deterministic order the manager
/// hands straight to the merge. Bytes that are not text arrive lossily, as
/// a record that will not parse: named, and deletable from its row.
#[tauri::command(async)]
pub fn roles_list() -> Result<Vec<RoleFileDto>, String> {
    let files = folder()?.read()?;
    Ok(files.into_iter().map(|file| RoleFileDto { id: file.id, content: String::from_utf8_lossy(&file.bytes).into_owned() }).collect())
}

/// Write one role's file. Content is composed and validated by the
/// webview; the folder refuses unsafe path segments.
#[tauri::command(async)]
pub fn roles_save(id: String, content: String) -> Result<(), String> {
    folder()?.put(&id, &content)
}

/// Remove one role's file. Missing is fine — it is the outcome asked for.
#[tauri::command(async)]
pub fn roles_delete(id: String) -> Result<(), String> {
    folder()?.delete(&id)
}

fn folder() -> Result<RoleDir, String> {
    let home = crate::paths::keepdeck_home().ok_or("no home directory for roles")?;
    Ok(RoleDir::new(home.join("roles")))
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
}
