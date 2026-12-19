pub mod error;
pub mod index;
pub mod loader;
pub mod registry;
pub mod schema;
pub mod tree;

#[cfg(test)]
mod index_test;
#[cfg(test)]
mod tree_test;

pub use error::RegistryError;
pub use index::InvertedIndex;
pub use loader::{
    check_manifest_permissions, load_manifest_into_registry, load_server_config_from_file,
};
pub use registry::Registry;
pub use schema::{compact_schema, compute_schema_hash};
pub use tree::CategoryTreeNode;
