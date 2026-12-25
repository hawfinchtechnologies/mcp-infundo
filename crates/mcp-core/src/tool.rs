use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::backend::BackendRef;
use crate::risk::RiskLevel;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolNode {
    pub id: String,
    pub path: Vec<String>,
    pub name: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub backend_ref: BackendRef,
    pub risk_level: RiskLevel,
    pub version: String,
    pub schema_hash: String,
    pub input_schema: Value,
    #[serde(default)]
    pub remote_name: Option<String>,
    #[serde(default)]
    pub max_output_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: String,
    pub path: Vec<String>,
    pub name: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub risk_level: RiskLevel,
    pub compact_schema: Value,
    pub score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub tool_id: String,
    pub success: bool,
    pub data: Value,
    pub truncated: bool,
    pub message: Option<String>,
}
