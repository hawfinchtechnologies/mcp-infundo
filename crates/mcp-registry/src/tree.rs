use std::collections::HashMap;

#[derive(Default, Debug, Clone)]
pub struct CategoryTreeNode {
    pub name: String,
    pub children: HashMap<String, CategoryTreeNode>,
    pub tool_ids: Vec<String>,
}

impl CategoryTreeNode {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            children: HashMap::new(),
            tool_ids: Vec::new(),
        }
    }

    pub fn insert_path(&mut self, path: &[String], tool_id: &str) {
        if path.is_empty() {
            if !self.tool_ids.contains(&tool_id.to_string()) {
                self.tool_ids.push(tool_id.to_string());
            }
            return;
        }

        let segment = &path[0];
        let child = self
            .children
            .entry(segment.clone())
            .or_insert_with(|| CategoryTreeNode::new(segment));

        child.insert_path(&path[1..], tool_id);
    }

    pub fn find_tools_in_subtree(&self) -> Vec<String> {
        let mut result = self.tool_ids.clone();
        for child in self.children.values() {
            result.extend(child.find_tools_in_subtree());
        }
        result
    }

    pub fn get_node(&self, path: &[String]) -> Option<&CategoryTreeNode> {
        if path.is_empty() {
            return Some(self);
        }
        if let Some(child) = self.children.get(&path[0]) {
            child.get_node(&path[1..])
        } else {
            None
        }
    }
}
