use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use tracing::info;

use mcp_core::ToolNode;

use crate::error::RegistryError;
use crate::registry::Registry;

pub fn check_manifest_permissions(_path: &Path) -> Result<(), RegistryError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::env::var("MCP_ALLOW_INSECURE_MANIFEST").is_ok() {
            return Ok(());
        }
        let meta = std::fs::metadata(_path)?;
        let mode = meta.permissions().mode();
        if (mode & 0o022) != 0 {
            return Err(RegistryError::InsecurePermissions(
                _path.display().to_string(),
                format!(
                    "File mode {:04o} is writable by group or others (expected 0644 or 0600)",
                    mode & 0o777
                ),
            ));
        }
    }
    #[cfg(not(unix))]
    {
        tracing::warn!(
            path = %_path.display(),
            "Manifest/config file permission checks are not enforced on this platform; restrict file ACLs manually."
        );
    }
    Ok(())
}

pub fn load_manifest_into_registry<P: AsRef<Path>>(
    registry: &mut Registry,
    path: P,
) -> Result<usize, RegistryError> {
    let path_ref = path.as_ref();
    check_manifest_permissions(path_ref)?;

    let file = File::open(path_ref)?;
    let reader = BufReader::new(file);
    let tools: Vec<ToolNode> =
        serde_json::from_reader(reader).map_err(|e| RegistryError::Parse(e.to_string()))?;

    let count = tools.len();
    for tool in tools {
        registry.register(tool)?;
    }

    info!(
        loaded_count = count,
        "Successfully populated registry from manifest"
    );
    Ok(count)
}

pub fn load_server_config_from_file<P: AsRef<Path>>(
    path: P,
) -> Result<mcp_core::ServerConfigFile, RegistryError> {
    let path_ref = path.as_ref();
    check_manifest_permissions(path_ref)?;

    let file = File::open(path_ref)?;
    let reader = BufReader::new(file);
    let config: mcp_core::ServerConfigFile =
        serde_json::from_reader(reader).map_err(|e| RegistryError::Parse(e.to_string()))?;

    info!(
        servers_count = config.servers.len(),
        "Successfully loaded server config file"
    );
    Ok(config)
}
