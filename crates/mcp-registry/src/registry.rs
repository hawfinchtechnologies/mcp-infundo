use std::collections::HashMap;
use std::sync::Arc;
use tracing::{debug, info};

use mcp_core::{SearchHit, ToolNode};

use crate::error::RegistryError;
use crate::index::InvertedIndex;
use crate::schema::{compact_schema, compute_schema_hash};
use crate::tree::CategoryTreeNode;

#[derive(Clone, Default)]
pub struct Registry {
    tools: HashMap<String, Arc<ToolNode>>,
    tree: CategoryTreeNode,
    index: InvertedIndex,
}

impl Registry {
    pub fn new() -> Self {
        Self {
            tools: HashMap::new(),
            tree: CategoryTreeNode::new("root"),
            index: InvertedIndex::new(),
        }
    }

    /// Constructs a fresh registry off-lock from an iterator of tools.
    /// Deduplicates and isolates individual tool registration failures.
    pub fn from_tools<I>(tools: I) -> Result<Self, RegistryError>
    where
        I: IntoIterator<Item = ToolNode>,
    {
        let mut reg = Self::new();
        for tool in tools {
            if reg.tools.contains_key(&tool.id) {
                tracing::warn!(tool_id = %tool.id, "Tool ID collision/duplicate in registry; skipping");
                continue;
            }
            if let Err(e) = reg.register(tool) {
                tracing::warn!(error = %e, "Failed to register tool in from_tools; skipping");
            }
        }
        Ok(reg)
    }

    pub fn all_tools(&self) -> Vec<Arc<ToolNode>> {
        self.tools.values().cloned().collect()
    }

    pub fn tools(&self) -> &HashMap<String, Arc<ToolNode>> {
        &self.tools
    }

    pub fn register(&mut self, mut tool: ToolNode) -> Result<(), RegistryError> {
        let expected_hash = compute_schema_hash(&tool.input_schema);
        if tool.schema_hash.is_empty() {
            if std::env::var("MCP_REQUIRE_SCHEMA_HASH").is_ok() {
                return Err(RegistryError::MissingSchemaHash(tool.id.clone()));
            }
            tool.schema_hash = expected_hash;
        } else if tool.schema_hash != expected_hash {
            return Err(RegistryError::HashMismatch(
                tool.id.clone(),
                tool.schema_hash.clone(),
                expected_hash,
            ));
        }

        if self.tools.contains_key(&tool.id) {
            return Err(RegistryError::Duplicate(tool.id.clone()));
        }

        info!(tool_id = %tool.id, path = ?tool.path, "Registering tool in graph");

        let param_names: Vec<String> = tool
            .input_schema
            .get("properties")
            .and_then(|p| p.as_object())
            .map(|obj| obj.keys().cloned().collect())
            .unwrap_or_default();

        self.tree.insert_path(&tool.path, &tool.id);
        self.index.index_tool_with_params(
            &tool.id,
            &tool.name,
            &tool.summary,
            &tool.tags,
            &tool.aliases,
            &param_names,
        );

        self.tools.insert(tool.id.clone(), Arc::new(tool));
        Ok(())
    }

    pub fn get_tool(&self, id: &str) -> Option<Arc<ToolNode>> {
        self.tools.get(id).cloned()
    }

    pub fn tool_count(&self) -> usize {
        self.tools.len()
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let scores = self.index.search(query);
        let mut hits: Vec<SearchHit> = Vec::new();

        for (id, score) in scores {
            if let Some(tool) = self.tools.get(&id) {
                hits.push(SearchHit {
                    id: tool.id.clone(),
                    path: tool.path.clone(),
                    name: tool.name.clone(),
                    summary: tool.summary.clone(),
                    tags: tool.tags.clone(),
                    risk_level: tool.risk_level,
                    compact_schema: compact_schema(&tool.input_schema),
                    score,
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        hits.truncate(limit);

        debug!(query = %query, result_count = hits.len(), "Search completed");
        hits
    }

    /// Returns closest tool IDs for recoverable `isError` hints when a model supplies an unknown ID.
    pub fn suggest_similar_ids(&self, unknown_id: &str, limit: usize) -> Vec<String> {
        let mut candidates: Vec<(String, f32)> =
            self.index.search(unknown_id).into_iter().collect();

        let target = unknown_id.to_lowercase();
        for tool in self.tools.values() {
            let tid = tool.id.to_lowercase();
            let alias_match = tool.aliases.iter().any(|a| a.to_lowercase() == target);
            let bonus = if alias_match {
                25.0
            } else if tid.contains(&target) || target.contains(&tid) {
                8.0
            } else {
                bigram_similarity(&target, &tid) * 5.0
            };
            if bonus > 0.5 {
                if let Some(entry) = candidates.iter_mut().find(|(id, _)| id == &tool.id) {
                    entry.1 += bonus;
                } else {
                    candidates.push((tool.id.clone(), bonus));
                }
            }
        }

        candidates.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        candidates
            .into_iter()
            .take(limit)
            .map(|(id, _)| id)
            .collect()
    }

    /// Summarizes top-level categories and tool counts for fallback browsing when search returns no hits.
    pub fn categories_summary(&self) -> Vec<(String, usize)> {
        let mut cats: Vec<(String, usize)> = self
            .tree
            .children
            .iter()
            .map(|(name, node)| (name.clone(), node.find_tools_in_subtree().len()))
            .collect();
        cats.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        cats
    }
}

fn bigram_similarity(a: &str, b: &str) -> f32 {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.len() < 2 || b_chars.len() < 2 {
        return 0.0;
    }
    let a_bg: Vec<(char, char)> = a_chars.windows(2).map(|w| (w[0], w[1])).collect();
    let b_bg: Vec<(char, char)> = b_chars.windows(2).map(|w| (w[0], w[1])).collect();
    let matches = a_bg.iter().filter(|bg| b_bg.contains(bg)).count() as f32;
    (2.0 * matches) / ((a_bg.len() + b_bg.len()) as f32)
}
