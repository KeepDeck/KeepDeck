use serde::Deserialize;
use ts_rs::TS;

/// No filesystem paths. The selected directory belongs to lifecycle.
#[derive(Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
#[ts(export, export_to = "gitOperations/")]
pub enum GitSetup {
    Init,
    Clone { url: String },
}

impl std::fmt::Debug for GitSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Init => "Init",
            Self::Clone { .. } => "Clone",
        })
    }
}
