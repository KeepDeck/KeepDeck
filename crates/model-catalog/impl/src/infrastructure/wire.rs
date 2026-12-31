//! What crosses to the page and back: values and codes.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::catalog::{Catalog, Effort, Gap, Row};
use crate::domain::lists::{Age, Answer, Place, Want, WorkspaceRef};

/// Read the agent's models at this place, and answer by this attempt.
#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsReadAsk")]
pub struct ReadAsk {
    #[ts(type = "number")]
    pub attempt: u64,
    pub place: PlaceForm,
}

/// Where the models are asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsPlace")]
pub struct PlaceForm {
    pub agent: String,
    #[ts(inline)]
    pub workspace: WorkspaceForm,
    pub cwd: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceForm {
    pub id: String,
    pub instance: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsWant")]
pub enum WantForm {
    /// The list that is held, if there is one.
    Held,
    /// One read from now on, or being read now.
    Fresh,
    /// The list that is held, if it has the choice; else as `Fresh`.
    Settled,
}

/// A read's list, and the CLI's version it was read with; null where that is
/// not known.
#[derive(Clone, Debug, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsRead")]
pub struct ReadForm {
    pub catalog: CatalogForm,
    pub version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsAnswer")]
pub enum AnswerForm {
    /// No plugin offers a list for this agent.
    NotOffered,
    /// `gap` is what the list lacks of the choice asked with.
    Ready { catalog: CatalogForm, age: AgeForm, gap: Option<GapForm> },
    /// No list is held, and the read failed.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsGap")]
pub enum GapForm {
    /// It has no such model.
    Model,
    /// It has the model, which has no such level.
    Effort,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelsAge")]
pub enum AgeForm {
    Fresh,
    /// It is due, and is being read again.
    Refreshing,
    /// The last read failed: this is the list before it.
    Stale,
}

/// `ModelCatalog` of the plugin API.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelCatalog")]
pub struct CatalogForm {
    pub models: Vec<RowForm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelRow")]
pub struct RowForm {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub resolved_id: Option<String>,
    pub efforts: Vec<EffortForm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "model-catalog/", rename = "ModelEffort")]
pub struct EffortForm {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub description: Option<String>,
}

impl From<Place> for PlaceForm {
    fn from(Place { agent, workspace: WorkspaceRef { id, instance }, cwd }: Place) -> PlaceForm {
        PlaceForm { agent, workspace: WorkspaceForm { id, instance }, cwd }
    }
}

impl From<PlaceForm> for Place {
    fn from(PlaceForm { agent, workspace: WorkspaceForm { id, instance }, cwd }: PlaceForm) -> Place {
        Place { agent, workspace: WorkspaceRef { id, instance }, cwd }
    }
}

impl From<WantForm> for Want {
    fn from(want: WantForm) -> Want {
        match want {
            WantForm::Held => Want::Held,
            WantForm::Fresh => Want::Fresh,
            WantForm::Settled => Want::Settled,
        }
    }
}

impl From<ReadForm> for (Catalog, Option<String>) {
    fn from(ReadForm { catalog, version }: ReadForm) -> Self {
        (catalog.into(), version)
    }
}

impl From<Answer> for AnswerForm {
    fn from(answer: Answer) -> AnswerForm {
        match answer {
            Answer::NotOffered => AnswerForm::NotOffered,
            Answer::Failed => AnswerForm::Failed,
            Answer::Ready { catalog, age, gap } => {
                let age = match age {
                    Age::Fresh => AgeForm::Fresh,
                    Age::Refreshing => AgeForm::Refreshing,
                    Age::Stale => AgeForm::Stale,
                };
                let gap = gap.map(|gap| match gap {
                    Gap::Model => GapForm::Model,
                    Gap::Effort => GapForm::Effort,
                });
                AnswerForm::Ready { catalog: Catalog::clone(&catalog).into(), age, gap }
            }
        }
    }
}

impl From<CatalogForm> for Catalog {
    fn from(CatalogForm { models, default_id }: CatalogForm) -> Catalog {
        Catalog { models: models.into_iter().map(Row::from).collect(), default_id }
    }
}

impl From<Catalog> for CatalogForm {
    fn from(Catalog { models, default_id }: Catalog) -> CatalogForm {
        CatalogForm { models: models.into_iter().map(RowForm::from).collect(), default_id }
    }
}

impl From<RowForm> for Row {
    fn from(RowForm { id, label, version, description, resolved_id, efforts, default_effort }: RowForm) -> Row {
        let effort = |EffortForm { id, label, description }| Effort { id, label, description };
        let efforts = efforts.into_iter().map(effort).collect();
        Row { id, label, version, description, resolved_id, efforts, default_effort }
    }
}

impl From<Row> for RowForm {
    fn from(Row { id, label, version, description, resolved_id, efforts, default_effort }: Row) -> RowForm {
        let form = |Effort { id, label, description }| EffortForm { id, label, description };
        let efforts = efforts.into_iter().map(form).collect();
        RowForm { id, label, version, description, resolved_id, efforts, default_effort }
    }
}
