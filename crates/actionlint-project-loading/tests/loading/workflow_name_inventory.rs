use indoc::formatdoc;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use actionlint_project_loading::host_ports::FileSystem;
use actionlint_project_loading::host_ports::FileSystemError;
use actionlint_project_loading::host_ports::FileSystemFailure;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_loading::loading::read_workflow_name_inventory;
use actionlint_project_model::DeclaredWorkflowName;
use actionlint_project_model::Project;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::WorkflowNameCoverage;
use actionlint_project_model::WorkflowNameDeclaration;
use actionlint_project_model::WorkflowNameInventory;

use crate::FailingFileSystem;
use crate::built;
use crate::discover_named_files;

fn named(name: &str) -> String {
    formatdoc! {r#"
        name: {name}
        on: push
    "#}
}

fn workflows_repository() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.github/workflows/ci.yml", named("CI"))
        .with_file("repo/.github/workflows/nightly.yml", named("Nightly"))
        .with_file("repo/.github/workflows/unnamed.yaml", "on: push\n")
        .with_file(
            "repo/.github/workflows/expression.yml",
            named("${{ 'Release' }}"),
        )
        .with_file("repo/.github/workflows/list.yml", "- not a workflow\n")
        .with_file("repo/.github/workflows/nested/deep.yml", named("Deep"))
        .with_file("repo/.github/workflows/notes.md", "# notes\n")
}

fn inventory_of(file_system: &dyn FileSystem, scope: RepositoryFileScope) -> Project {
    let mut discovered = discover_named_files(
        file_system,
        &NoGitRepository,
        "repo",
        &[".github/workflows/ci.yml"],
    )
    .unwrap();
    discovered.builder_mut().record_repository_file_scope(scope);
    read_workflow_name_inventory(&mut discovered, file_system).unwrap();
    built(discovered)
}

fn described_entries(project: &Project) -> (Vec<String>, Option<WorkflowNameCoverage>) {
    let WorkflowNameInventory::Read { entries, coverage } = project.workflow_name_inventory()
    else {
        return (Vec::new(), None);
    };
    let described = entries
        .iter()
        .map(|entry| {
            let state = match &entry.declaration {
                WorkflowNameDeclaration::Read { source, name } => {
                    let source = project.source(*source).unwrap();
                    match name {
                        DeclaredWorkflowName::Literal { value, span } => format!(
                            "{} names {value} at \"{}\"",
                            source.name(),
                            source.slice(*span).unwrap()
                        ),
                        DeclaredWorkflowName::WithoutName => {
                            format!("{} has no name", source.name())
                        }
                        DeclaredWorkflowName::NotParsed => {
                            format!("{} is not parsed", source.name())
                        }
                    }
                }
                WorkflowNameDeclaration::FileUnreadable { detail } => {
                    format!("unreadable: {detail}")
                }
            };
            format!("{}: {state}", entry.repository_path)
        })
        .collect();
    (described, Some(*coverage))
}

#[test]
fn the_inventory_reads_every_workflow_file_of_the_workflows_directory_beside_a_named_file() {
    let project = inventory_of(
        &workflows_repository(),
        RepositoryFileScope::WholeRepository,
    );
    similar_asserts::assert_eq!(
        actual: described_entries(&project),
        expected: (
            vec![
                ".github/workflows/ci.yml: repo/.github/workflows/ci.yml names CI at \"CI\""
                    .to_owned(),
                ".github/workflows/expression.yml: repo/.github/workflows/expression.yml names Release at \"${{ 'Release' }}\"".to_owned(),
                ".github/workflows/list.yml: repo/.github/workflows/list.yml is not parsed"
                    .to_owned(),
                ".github/workflows/nightly.yml: repo/.github/workflows/nightly.yml names Nightly at \"Nightly\"".to_owned(),
                ".github/workflows/unnamed.yaml: repo/.github/workflows/unnamed.yaml has no name"
                    .to_owned(),
            ],
            Some(WorkflowNameCoverage::EveryWorkflowFile)
        )
    );
    similar_asserts::assert_eq!(
        actual: project
            .documents()
            .iter()
            .map(|document| document.source().name())
            .collect::<Vec<_>>(),
        expected: ["repo/.github/workflows/ci.yml"]
    );
    let WorkflowNameInventory::Read { entries, .. } = project.workflow_name_inventory() else {
        panic!("{:?}", project.workflow_name_inventory());
    };
    similar_asserts::assert_eq!(
        actual: entries[0].declaration,
        expected: WorkflowNameDeclaration::Read {
            source: project.documents()[0].source().id(),
            name: DeclaredWorkflowName::Literal {
                value: "CI".to_owned(),
                span: project.documents()[0]
                    .workflow()
                    .unwrap()
                    .name
                    .as_ref()
                    .unwrap()
                    .span,
            },
        }
    );
}

#[test]
fn the_inventory_of_supplied_files_and_of_a_repository_without_workflows_directory() {
    let project = inventory_of(
        &workflows_repository(),
        RepositoryFileScope::SuppliedFilesOnly,
    );
    similar_asserts::assert_eq!(
        actual: described_entries(&project).1,
        expected: Some(WorkflowNameCoverage::SuppliedFilesOnly)
    );
    let file_system = InMemoryFileSystem::new().with_file("repo/action.yml", "name: a\n");
    let mut discovered =
        discover_named_files(&file_system, &NoGitRepository, "repo", &["action.yml"]).unwrap();
    read_workflow_name_inventory(&mut discovered, &file_system).unwrap();
    similar_asserts::assert_eq!(
        actual: built(discovered).workflow_name_inventory(),
        expected: &WorkflowNameInventory::Read {
            entries: Vec::new(),
            coverage: WorkflowNameCoverage::EveryWorkflowFile
        }
    );
}

#[test]
fn an_unreadable_directory_or_file_is_a_state_of_the_inventory() {
    let denied = |path: &str| {
        FileSystemError::new(
            Path::new(path),
            FileSystemFailure::Io(io::ErrorKind::PermissionDenied),
        )
        .to_string()
    };
    let unreadable_directory = FailingFileSystem {
        inner: workflows_repository(),
        failing_path: PathBuf::from("repo/.github/workflows"),
    };
    similar_asserts::assert_eq!(
        actual: inventory_of(&unreadable_directory, RepositoryFileScope::WholeRepository)
            .workflow_name_inventory(),
        expected: &WorkflowNameInventory::DirectoryUnreadable {
            detail: denied("repo/.github/workflows")
        }
    );
    let unreadable_file = FailingFileSystem {
        inner: workflows_repository(),
        failing_path: PathBuf::from("repo/.github/workflows/nightly.yml"),
    };
    similar_asserts::assert_eq!(
        actual: described_entries(&inventory_of(
            &unreadable_file,
            RepositoryFileScope::WholeRepository
        ))
        .0[3],
        expected: format!(
            ".github/workflows/nightly.yml: unreadable: {}",
            denied("repo/.github/workflows/nightly.yml")
        )
    );
}
