//! What an agent offers, as its plugin says it. What a good list is was
//! checked where the plugin was called; here it is kept, and a choice is held
//! against it.

use keepdeck_lifecycle_api::ModelChoice;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub models: Vec<Row>,
    /// The id of the row the CLI starts on when nothing is chosen.
    pub default_id: Option<String>,
}

/// What a list lacks of a choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// The model.
    Model,
    /// The effort: the model is there, and has no such level.
    Effort,
}

impl Catalog {
    /// What it lacks of `choice`; nothing, when that can be started on.
    pub fn gap(&self, choice: &ModelChoice) -> Option<Gap> {
        let Some(row) = self.models.iter().find(|row| row.id == choice.id) else { return Some(Gap::Model) };
        let lacks = |level: &String| row.efforts.iter().all(|effort| effort.id != *level);
        choice.effort.as_ref().is_some_and(lacks).then_some(Gap::Effort)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub version: Option<String>,
    /// What the model is for, in the CLI's own words.
    pub description: Option<String>,
    /// What an alias stands for now.
    pub resolved_id: Option<String>,
    /// Empty: this model has no levels.
    pub efforts: Vec<Effort>,
    pub default_effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effort {
    pub id: String,
    pub label: String,
    /// What the level does, in the CLI's own words.
    pub description: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_needs_its_model_and_where_it_has_one_its_level() {
        let row = |id: &str, efforts: &[&str]| Row {
            id: id.into(),
            label: id.into(),
            version: None,
            description: None,
            resolved_id: None,
            efforts: efforts.iter().map(|id| Effort { id: (*id).into(), label: (*id).into(), description: None }).collect(),
            default_effort: None,
        };
        let catalog = Catalog { models: vec![row("one", &["low", "high"]), row("plain", &[])], default_id: None };
        for (id, effort, gap) in [
            ("one", None, None),
            ("one", Some("high"), None),
            ("one", Some("max"), Some(Gap::Effort)),
            ("plain", Some("low"), Some(Gap::Effort)),
            ("two", Some("low"), Some(Gap::Model)),
        ] {
            let choice = ModelChoice { id: id.into(), effort: effort.map(String::from) };
            assert_eq!(catalog.gap(&choice), gap, "{choice:?}");
        }
    }
}
