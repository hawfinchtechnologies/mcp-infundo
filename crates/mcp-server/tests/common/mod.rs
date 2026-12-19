#![allow(dead_code)]
use std::io::Write;

pub fn create_mock_child_script(script_name: &str) -> std::path::PathBuf {
    let script = r#"
import sys, json, os

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    method = req.get("method", "")
    req_id = req.get("id")
    if method == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": {"protocolVersion": "2024-11-05"}}), flush=True)
    elif method == "tools/list":
        res = {
            "tools": [
                {
                    "name": "lookup_user",
                    "description": "Lookup user details by username",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "username": {"type": "string"}
                        },
                        "required": ["username"]
                    },
                    "annotations": {
                        "readOnlyHint": True
                    }
                }
            ]
        }
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
    elif method == "tools/call":
        called_name = req.get("params", {}).get("name")
        args = req.get("params", {}).get("arguments", {})
        res = {
            "content": [{"type": "text", "text": f"Found user {args.get('username')}"}],
            "called_name": called_name,
            "pid": os.getpid()
        }
        print(json.dumps({"jsonrpc": "2.0", "id": req_id, "result": res}), flush=True)
"#;
    let path = std::env::temp_dir().join(script_name);
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(script.as_bytes()).unwrap();
    path
}

pub fn create_config_file(path: &std::path::Path, content: &str) {
    std::fs::write(path, content).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o600);
        std::fs::set_permissions(path, perms).unwrap();
    }
}

