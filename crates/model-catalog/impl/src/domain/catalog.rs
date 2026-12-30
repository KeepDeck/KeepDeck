//! What an agent offers, as its plugin says it. What a good list is was
//! checked where the plugin was called; here it is only kept.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pub models: Vec<Row>,
    /// The id of the row the CLI starts on when nothing is chosen.
    pub default_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub version: Option<String>,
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
}
