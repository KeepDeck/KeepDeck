//! Native components of bundled plugins. External plugins cannot register
//! callbacks that identify callers on the MCP or hook bridge.
use crate::service_client::Adapter;

#[path = "codex/native/mod.rs"]
mod codex;

pub(crate) static SERVICE_ADAPTERS: &[Adapter] = &[codex::ADAPTER];
