//! Data model for GOAP action libraries (`goap_actions.json`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoapAction {
    pub id: String,
    pub cost_s: u32,
    #[serde(default)]
    pub requires: HashMap<String, i32>,
    #[serde(default)]
    pub consumes: HashMap<String, i32>,
    #[serde(default)]
    pub produces: HashMap<String, i32>,
    #[serde(default)]
    pub exec: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoapLibrary {
    pub schema_version: u32,
    pub mc_version: String,
    pub actions: Vec<GoapAction>,
}

impl GoapLibrary {
    /// Load the GOAP action library for the active Minecraft version.
    pub fn load_default() -> Result<Self, String> {
        crate::load_goap(&crate::active_version())
    }

    /// Structural validation of a parsed library.
    pub fn validate(&self) -> Result<(), String> {
        if self.actions.is_empty() {
            return Err("goap library has no actions".into());
        }
        for a in &self.actions {
            if a.id.trim().is_empty() {
                return Err("goap action with empty id".into());
            }
            if a.produces.is_empty() {
                return Err(format!("goap action '{}' produces nothing", a.id));
            }
        }
        Ok(())
    }
}
