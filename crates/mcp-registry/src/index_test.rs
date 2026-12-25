#[cfg(test)]
mod tests {
    use crate::loader::check_manifest_permissions;
    use crate::{InvertedIndex, Registry, RegistryError};
    use mcp_core::{BackendRef, RiskLevel, ToolNode};
    use serde_json::json;

    #[test]
    fn test_inverted_index_keyword_match() {
        let mut index = InvertedIndex::new();
        index.index_tool(
            "image_gen",
            "image_generate",
            "Generate images from text",
            &["art".into(), "image".into()],
            &["create_image".into()],
        );

        let hits = index.search("generate image");
        assert!(hits.contains_key("image_gen"));
        assert!(hits["image_gen"] > 0.0);
    }

    #[test]
    fn test_bm25_synonym_expansion_and_suggestions() {
        let mut reg = Registry::new();
        reg.register(ToolNode {
            id: "filesystem_list_v1".into(),
            path: vec!["filesystem".into(), "list".into()],
            name: "filesystem_list_v1".into(),
            summary: "List all entries inside a directory path".into(),
            tags: vec!["filesystem".into(), "directory".into()],
            aliases: vec!["list_directory".into()],
            backend_ref: BackendRef::InternalStub,
            risk_level: RiskLevel::Readonly,
            version: "1.0.0".into(),
            schema_hash: "".into(),
            input_schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
            remote_name: None,
            max_output_bytes: None,
        })
        .unwrap();

        // Synonym query "ls folder" should match "directory" and "list"
        let hits = reg.search("ls folder", 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].id, "filesystem_list_v1");

        // Closest ID suggestion for hallucinated tool name
        let suggestions = reg.suggest_similar_ids("list_dir", 3);
        assert!(suggestions.contains(&"filesystem_list_v1".to_string()));

        // Non-ASCII / multi-byte UTF-8 tool ID queries must not panic on char boundaries
        let utf8_suggestions = reg.suggest_similar_ids("🔥filesystem_list_v1_äöü", 3);
        assert!(utf8_suggestions.contains(&"filesystem_list_v1".to_string()));
    }

    #[test]
    fn test_schema_hash_pinning_rejects_mismatch() {
        let mut reg = Registry::new();
        let res = reg.register(ToolNode {
            id: "tampered_tool".into(),
            path: vec!["sec".into()],
            name: "tampered_tool".into(),
            summary: "Tool with wrong pinned schema hash".into(),
            tags: vec![],
            aliases: vec![],
            backend_ref: BackendRef::InternalStub,
            risk_level: RiskLevel::Readonly,
            version: "1.0.0".into(),
            schema_hash: "0000000000000000000000000000000000000000000000000000000000000000".into(),
            input_schema: json!({"type": "object"}),
            remote_name: None,
            max_output_bytes: None,
        });
        assert!(matches!(res, Err(RegistryError::HashMismatch(_, _, _))));
    }

    #[cfg(unix)]
    #[test]
    fn test_manifest_permission_check_blocks_world_writable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = std::env::temp_dir().join("mcp_test_insecure_manifest.json");
        std::fs::write(&tmp, b"[]").unwrap();

        // Set world-writable 0666
        let mut perms = std::fs::metadata(&tmp).unwrap().permissions();
        perms.set_mode(0o666);
        std::fs::set_permissions(&tmp, perms).unwrap();

        let res = check_manifest_permissions(&tmp);
        assert!(matches!(res, Err(RegistryError::InsecurePermissions(_, _))));

        // Set 0644 -> should pass
        let mut safe_perms = std::fs::metadata(&tmp).unwrap().permissions();
        safe_perms.set_mode(0o644);
        std::fs::set_permissions(&tmp, safe_perms).unwrap();
        assert!(check_manifest_permissions(&tmp).is_ok());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_registry_from_tools_off_lock_build() {
        let tool1 = ToolNode {
            id: "tool_1".into(),
            path: vec!["math".into()],
            name: "tool_1".into(),
            summary: "first tool".into(),
            tags: vec!["math".into()],
            aliases: vec![],
            backend_ref: BackendRef::InternalStub,
            risk_level: RiskLevel::Safe,
            version: "1.0.0".into(),
            schema_hash: "".into(),
            input_schema: json!({"type": "object"}),
            remote_name: None,
            max_output_bytes: None,
        };

        let tool2 = ToolNode {
            id: "tool_2".into(),
            path: vec!["file".into()],
            name: "tool_2".into(),
            summary: "second tool".into(),
            tags: vec!["file".into()],
            aliases: vec![],
            backend_ref: BackendRef::InternalStub,
            risk_level: RiskLevel::Readonly,
            version: "1.0.0".into(),
            schema_hash: "".into(),
            input_schema: json!({"type": "object"}),
            remote_name: None,
            max_output_bytes: None,
        };

        // Duplicate tool1 should be deduplicated/skipped gracefully
        let tools = vec![tool1.clone(), tool2.clone(), tool1.clone()];
        let reg = Registry::from_tools(tools).expect("from_tools should succeed");
        assert_eq!(reg.tool_count(), 2);
        assert!(reg.get_tool("tool_1").is_some());
        assert!(reg.get_tool("tool_2").is_some());

        // Search hits work immediately on newly built registry
        let hits = reg.search("math", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "tool_1");
    }

    #[cfg(unix)]
    #[test]
    fn test_load_server_config_from_file_permissions() {
        use crate::loader::load_server_config_from_file;
        use std::os::unix::fs::PermissionsExt;

        let tmp = std::env::temp_dir().join("mcp_test_server_config.json");
        let valid_json = r#"{
            "mcpServers": {
                "test-server": {
                    "command": "python3",
                    "args": []
                }
            }
        }"#;
        std::fs::write(&tmp, valid_json).unwrap();

        // 1. World-writable (0666) must fail
        let mut perms = std::fs::metadata(&tmp).unwrap().permissions();
        perms.set_mode(0o666);
        std::fs::set_permissions(&tmp, perms).unwrap();
        let res = load_server_config_from_file(&tmp);
        assert!(matches!(res, Err(RegistryError::InsecurePermissions(_, _))));

        // 2. Safe permissions (0600 or 0644) must succeed
        let mut safe_perms = std::fs::metadata(&tmp).unwrap().permissions();
        safe_perms.set_mode(0o600);
        std::fs::set_permissions(&tmp, safe_perms).unwrap();
        let config = load_server_config_from_file(&tmp).expect("should load config");
        assert_eq!(config.servers.len(), 1);
        assert!(config.servers.contains_key("test-server"));

        let _ = std::fs::remove_file(&tmp);
    }
}
