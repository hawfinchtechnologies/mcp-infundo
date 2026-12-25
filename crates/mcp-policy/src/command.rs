use std::collections::HashSet;
use std::path::PathBuf;

pub(crate) fn resolve_allowlist<I, S>(entries: I) -> HashSet<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    entries
        .into_iter()
        .map(|e| e.as_ref().trim().to_string())
        .filter(|e| !e.is_empty())
        .map(|e| {
            resolve_executable(&e)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(e)
        })
        .collect()
}

pub(crate) fn resolve_executable(command: &str) -> Option<PathBuf> {
    if command.contains('/') || command.contains('\\') {
        return std::fs::canonicalize(command).ok();
    }
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(command))
        .find(|candidate| candidate.is_file())
        .and_then(|candidate| std::fs::canonicalize(candidate).ok())
}
