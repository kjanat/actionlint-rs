use std::path::{Component, Path};

use actionlint_project_model::{DocumentKind, DocumentRole};

const WORKFLOW_EXTENSIONS: [&str; 2] = [".yml", ".yaml"];
const ACTION_MANIFEST_NAMES: [&str; 2] = ["action.yml", "action.yaml"];

pub fn classify_discovered_file(repository_path: &str) -> Option<(DocumentKind, DocumentRole)> {
    let segments: Vec<&str> = repository_path.split('/').collect();
    if let [".github", "workflows", name] = segments.as_slice()
        && WORKFLOW_EXTENSIONS
            .iter()
            .any(|extension| name.len() > extension.len() && name.ends_with(extension))
    {
        return Some((
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        ));
    }
    segments
        .last()
        .filter(|name| ACTION_MANIFEST_NAMES.contains(name))
        .map(|_| {
            (
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
        })
}

pub fn classify_named_file(repository_path: &str) -> (DocumentKind, DocumentRole) {
    classify_discovered_file(repository_path).unwrap_or((
        DocumentKind::Workflow,
        DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
    ))
}

pub fn location_name(root: &Path, repository_path: &str) -> String {
    if root
        .components()
        .all(|component| component == Component::CurDir)
    {
        repository_path.to_owned()
    } else {
        root.join(repository_path).to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflows_sit_directly_in_the_workflows_directory_with_a_yaml_extension() {
        let workflow = Some((
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        ));
        assert_eq!(
            classify_discovered_file(".github/workflows/ci.yml"),
            workflow
        );
        assert_eq!(
            classify_discovered_file(".github/workflows/ci.yaml"),
            workflow
        );
        assert_eq!(classify_discovered_file(".github/workflows/.yml"), None);
        assert_eq!(classify_discovered_file(".github/workflows/ci.json"), None);
        assert_eq!(
            classify_discovered_file(".github/workflows/nested/ci.yml"),
            None
        );
        assert_eq!(
            classify_discovered_file("sub/.github/workflows/ci.yml"),
            None
        );
    }

    #[test]
    fn action_manifests_are_found_by_file_name_anywhere() {
        let manifest = Some((
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        ));
        assert_eq!(classify_discovered_file("action.yml"), manifest);
        assert_eq!(
            classify_discovered_file("actions/setup/action.yaml"),
            manifest
        );
        assert_eq!(classify_discovered_file(".github/workflows/action.yml"), {
            Some((
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            ))
        });
        assert_eq!(classify_discovered_file("actions/Action.yml"), None);
        assert_eq!(classify_discovered_file("my-action.yml"), None);
    }

    #[test]
    fn a_named_file_outside_both_patterns_is_a_workflow_declared_by_the_caller() {
        assert_eq!(
            classify_named_file("examples/ci.yml"),
            (
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow)
            )
        );
        assert_eq!(
            classify_named_file("tools/action.yml"),
            (
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName
            )
        );
    }

    #[test]
    fn location_names_omit_a_current_directory_root() {
        assert_eq!(location_name(Path::new("."), "action.yml"), "action.yml");
        assert_eq!(location_name(Path::new(""), "action.yml"), "action.yml");
        assert_eq!(
            location_name(Path::new("fixtures/repo"), ".github/workflows/ci.yml"),
            "fixtures/repo/.github/workflows/ci.yml"
        );
    }
}
