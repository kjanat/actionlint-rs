use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::FileSystem;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginReference {
    LocalComponentFile { path: PathBuf },
}

impl fmt::Display for PluginReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LocalComponentFile { path } => path.display().fmt(formatter),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredPlugin {
    pub reference: PluginReference,
    pub options: String,
}

impl ConfiguredPlugin {
    pub fn component(path: PathBuf, options: String) -> Self {
        Self {
            reference: PluginReference::LocalComponentFile { path },
            options,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedPlugin {
    pub reference: PluginReference,
    pub component_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginResolutionError {
    UnreadableComponentFile { path: PathBuf, detail: String },
}

impl fmt::Display for PluginResolutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnreadableComponentFile { path, detail } => write!(
                formatter,
                "plugin component {} cannot be read: {detail}",
                path.display()
            ),
        }
    }
}

impl Error for PluginResolutionError {}

pub(crate) fn resolve_plugin(
    file_system: &dyn FileSystem,
    reference: &PluginReference,
) -> Result<ResolvedPlugin, PluginResolutionError> {
    let component_bytes =
        match reference {
            PluginReference::LocalComponentFile { path } => file_system
                .read_file_bytes(path)
                .map_err(|error| PluginResolutionError::UnreadableComponentFile {
                    path: path.clone(),
                    detail: error.to_string(),
                })?,
        };
    Ok(ResolvedPlugin {
        reference: reference.clone(),
        component_bytes,
    })
}

#[cfg(test)]
mod tests {
    use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;

    use super::*;

    const COMPONENT_BYTES: &[u8] = b"\0asm\x0d\0\x01\0\xff";

    #[test]
    fn a_local_component_file_resolves_to_its_bytes() {
        let path = PathBuf::from("plugins/component.wasm");
        let file_system = InMemoryFileSystem::new().with_file_of_bytes(&path, COMPONENT_BYTES);
        let reference = PluginReference::LocalComponentFile { path: path.clone() };
        let resolved = resolve_plugin(&file_system, &reference).unwrap();
        similar_asserts::assert_eq!(actual: resolved.reference, expected: reference);
        similar_asserts::assert_eq!(actual: resolved.component_bytes, expected: COMPONENT_BYTES);
        similar_asserts::assert_eq!(actual: reference.to_string(), expected: path.display().to_string());
    }

    #[test]
    fn a_missing_component_file_is_a_typed_resolution_error() {
        let path = PathBuf::from("plugins/missing-component.wasm");
        let error = resolve_plugin(
            &InMemoryFileSystem::new(),
            &PluginReference::LocalComponentFile { path: path.clone() },
        )
        .unwrap_err();
        let PluginResolutionError::UnreadableComponentFile {
            path: reported_path,
            detail,
        } = &error;
        similar_asserts::assert_eq!(actual: reported_path, expected: &path);
        similar_asserts::assert_eq!(
            actual: error.to_string(),
            expected: format!("plugin component {} cannot be read: {detail}", path.display())
        );
    }
}
