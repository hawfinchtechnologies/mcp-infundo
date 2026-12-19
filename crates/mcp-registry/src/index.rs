use std::collections::HashMap;

const BM25_K1: f32 = 1.2;
const BM25_B: f32 = 0.75;

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "that", "this", "into", "over", "under", "are", "was",
    "were", "can", "will", "use", "used", "using", "tool", "when", "you", "need", "only",
];

#[derive(Default, Debug, Clone)]
pub struct InvertedIndex {
    // token -> list of (tool_id, weighted_term_freq)
    index: HashMap<String, Vec<(String, f32)>>,
    // tool_id -> document length (sum of weighted terms)
    doc_lengths: HashMap<String, f32>,
    total_length: f32,
}

impl InvertedIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Normalizes a single word token via light suffix stripping.
    pub fn normalize_token(word: &str) -> String {
        let w = word.to_lowercase();
        if w.len() <= 3 {
            return w;
        }
        if let Some(stem) = w.strip_suffix("ies") {
            if stem.len() >= 2 {
                return format!("{}y", stem);
            }
        }
        if let Some(stem) = w.strip_suffix("ing") {
            if stem.len() >= 3 {
                return stem.to_string();
            }
        }
        if let Some(stem) = w.strip_suffix("es") {
            if stem.ends_with("sh")
                || stem.ends_with("ch")
                || stem.ends_with('x')
                || stem.ends_with('s')
            {
                return stem.to_string();
            }
        }
        if let Some(stem) = w.strip_suffix('s') {
            if !stem.ends_with('s') && stem.len() >= 3 {
                return stem.to_string();
            }
        }
        w
    }

    /// Splits text on non-alphanumeric boundaries AND underscores, returning normalized tokens.
    pub fn tokenize(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for raw in text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| s.len() > 1)
        {
            if STOPWORDS.contains(&raw) {
                continue;
            }
            let norm = Self::normalize_token(raw);
            out.push(norm.clone());
            if norm != raw {
                out.push(raw.to_string());
            }
        }
        out
    }

    /// Expands query tokens with domain synonyms to reduce search misses on small models.
    pub fn expand_synonyms(tokens: &[String]) -> Vec<(String, f32)> {
        let mut expanded: Vec<(String, f32)> = tokens.iter().map(|t| (t.clone(), 1.0)).collect();
        for t in tokens {
            let syns: &[&str] = match t.as_str() {
                "folder" | "dir" | "directory" => &["directory", "folder", "list", "path"],
                "ls" | "list" => &["list", "directory"],
                "cat" | "view" | "inspect" | "read" => &["read", "file", "text", "content"],
                "rm" | "del" | "delete" | "remove" => &["remove", "delete", "prune"],
                "find" | "lookup" | "search" | "locate" => &["search", "find", "query"],
                "db" | "sql" | "postgres" | "sqlite" => &["database", "sql", "query", "table"],
                "repo" | "repository" | "vcs" => &["git", "repository", "commit", "branch"],
                "k8s" | "kube" | "pod" => &["container", "k8s", "kubernetes", "pod"],
                "web" | "http" | "url" | "fetch" => &["network", "http", "fetch", "download"],
                _ => &[],
            };
            for &s in syns {
                if !expanded.iter().any(|(existing, _)| existing == s) {
                    expanded.push((s.to_string(), 0.65));
                }
            }
        }
        expanded
    }

    pub fn index_tool(
        &mut self,
        tool_id: &str,
        name: &str,
        summary: &str,
        tags: &[String],
        aliases: &[String],
    ) {
        self.index_tool_with_params(tool_id, name, summary, tags, aliases, &[]);
    }

    pub fn index_tool_with_params(
        &mut self,
        tool_id: &str,
        name: &str,
        summary: &str,
        tags: &[String],
        aliases: &[String],
        param_names: &[String],
    ) {
        // Exact full identifier token
        self.add_term(tool_id.to_lowercase(), tool_id, 5.0);

        // Name sub-tokens: weight 3.5
        for token in Self::tokenize(name) {
            self.add_term(token, tool_id, 3.5);
        }

        // Aliases: weight 3.0
        for alias in aliases {
            self.add_term(alias.to_lowercase(), tool_id, 4.0);
            for token in Self::tokenize(alias) {
                self.add_term(token, tool_id, 3.0);
            }
        }

        // Tags: weight 2.2
        for tag in tags {
            for token in Self::tokenize(tag) {
                self.add_term(token, tool_id, 2.2);
            }
        }

        // Parameter names: weight 1.5
        for param in param_names {
            for token in Self::tokenize(param) {
                self.add_term(token, tool_id, 1.5);
            }
        }

        // Summary: weight 1.0
        for token in Self::tokenize(summary) {
            self.add_term(token, tool_id, 1.0);
        }
    }

    fn add_term(&mut self, term: String, tool_id: &str, weight: f32) {
        let entries = self.index.entry(term).or_default();
        if let Some(existing) = entries.iter_mut().find(|(id, _)| id == tool_id) {
            existing.1 += weight;
        } else {
            entries.push((tool_id.to_string(), weight));
        }
        *self.doc_lengths.entry(tool_id.to_string()).or_insert(0.0) += weight;
        self.total_length += weight;
    }

    pub fn search(&self, query: &str) -> HashMap<String, f32> {
        let base_tokens = Self::tokenize(query);
        let query_terms = Self::expand_synonyms(&base_tokens);
        let mut scores = HashMap::new();

        let num_docs = (self.doc_lengths.len().max(1)) as f32;
        let avg_dl = (self.total_length / num_docs).max(1.0);

        for (token, q_boost) in query_terms {
            if let Some(hits) = self.index.get(&token) {
                let df = hits.len() as f32;
                let idf = (1.0 + (num_docs - df + 0.5) / (df + 0.5)).ln().max(0.1);
                for (id, tf) in hits {
                    let dl = self.doc_lengths.get(id).copied().unwrap_or(avg_dl);
                    let norm_tf = (tf * (BM25_K1 + 1.0))
                        / (tf + BM25_K1 * (1.0 - BM25_B + BM25_B * (dl / avg_dl)));
                    *scores.entry(id.clone()).or_insert(0.0) += idf * norm_tf * q_boost;
                }
            }
        }

        scores
    }
}
