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
        similar_asserts::assert_eq!(
            actual: classify_discovered_file(".github/workflows/ci.yml"),
            expected: workflow
        );
        similar_asserts::assert_eq!(
            actual: classify_discovered_file(".github/workflows/ci.yaml"),
            expected: workflow
        );
        similar_asserts::assert_eq!(actual: classify_discovered_file(".github/workflows/.yml"), expected: None);
        similar_asserts::assert_eq!(actual: classify_discovered_file(".github/workflows/ci.json"), expected: None);
        similar_asserts::assert_eq!(
            actual: classify_discovered_file(".github/workflows/nested/ci.yml"),
            expected: None
        );
        similar_asserts::assert_eq!(
            actual: classify_discovered_file("sub/.github/workflows/ci.yml"),
            expected: None
        );
    }

    #[test]
    fn action_manifests_are_found_by_file_name_anywhere() {
        let manifest = Some((
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        ));
        similar_asserts::assert_eq!(actual: classify_discovered_file("action.yml"), expected: manifest);
        similar_asserts::assert_eq!(
            actual: classify_discovered_file("actions/setup/action.yaml"),
            expected: manifest
        );
        similar_asserts::assert_eq!(actual: classify_discovered_file(".github/workflows/action.yml"), expected: {
            Some((
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            ))
        });
        similar_asserts::assert_eq!(actual: classify_discovered_file("actions/Action.yml"), expected: None);
        similar_asserts::assert_eq!(actual: classify_discovered_file("my-action.yml"), expected: None);
    }

    #[test]
    fn a_named_file_outside_both_patterns_is_a_workflow_declared_by_the_caller() {
        similar_asserts::assert_eq!(
            actual: classify_named_file("examples/ci.yml"),
            expected: (
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow)
            )
        );
        similar_asserts::assert_eq!(
            actual: classify_named_file("tools/action.yml"),
            expected: (
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName
            )
        );
    }

    #[test]
    fn location_names_omit_a_current_directory_root() {
        similar_asserts::assert_eq!(actual: location_name(Path::new("."), "action.yml"), expected: "action.yml");
        similar_asserts::assert_eq!(actual: location_name(Path::new(""), "action.yml"), expected: "action.yml");
        similar_asserts::assert_eq!(
            actual: location_name(Path::new("fixtures/repo"), ".github/workflows/ci.yml"),
            expected: "fixtures/repo/.github/workflows/ci.yml"
        );
    }
}
