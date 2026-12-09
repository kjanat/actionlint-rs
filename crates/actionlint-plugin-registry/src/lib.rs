use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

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
pub struct ResolvedPlugin {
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

fn read_component_file(path: &Path) -> Result<Vec<u8>, PluginResolutionError> {
    fs::read(path).map_err(|error| PluginResolutionError::UnreadableComponentFile {
        path: path.to_owned(),
        detail: error.to_string(),
    })
}

pub fn resolve_plugin(
    reference: &PluginReference,
) -> Result<ResolvedPlugin, PluginResolutionError> {
    let component_bytes = match reference {
        PluginReference::LocalComponentFile { path } => read_component_file(path)?,
    };
    Ok(ResolvedPlugin {
        reference: reference.clone(),
        component_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_component_file_resolves_to_its_bytes() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let reference = PluginReference::LocalComponentFile { path: path.clone() };
        let resolved = resolve_plugin(&reference).unwrap();
        similar_asserts::assert_eq!(actual: resolved.reference, expected: reference);
        similar_asserts::assert_eq!(actual: resolved.component_bytes, expected: fs::read(&path).unwrap());
        similar_asserts::assert_eq!(actual: reference.to_string(), expected: path.display().to_string());
    }

    #[test]
    fn a_missing_component_file_is_a_typed_resolution_error() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("missing-component.wasm");
        let error = resolve_plugin(&PluginReference::LocalComponentFile { path: path.clone() })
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
