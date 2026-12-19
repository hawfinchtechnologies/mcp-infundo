#[cfg(test)]
mod tests {
    use crate::CategoryTreeNode;

    #[test]
    fn test_tree_path_insertion_and_traversal() {
        let mut root = CategoryTreeNode::new("root");
        root.insert_path(&["media".into(), "image".into(), "gen".into()], "t1");
        root.insert_path(&["media".into(), "image".into(), "edit".into()], "t2");
        root.insert_path(&["filesystem".into(), "read".into()], "t3");

        let media_node = root
            .get_node(&["media".into(), "image".into()])
            .expect("media node found");
        let tools = media_node.find_tools_in_subtree();
        assert_eq!(tools.len(), 2);
        assert!(tools.contains(&"t1".to_string()));
        assert!(tools.contains(&"t2".to_string()));
    }
}
