use actionlint_workflow_documents::model::DocumentKind;

use crate::host_ports::DirectoryEntryKind;
use crate::host_ports::FileSystem;
use crate::host_ports::location_name;
use crate::loading::discovered_project::DiscoveredProject;
use actionlint_project_model::ProjectBuilderError;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::WorkflowNameCoverage;
use actionlint_project_model::WorkflowNameDeclaration;
use actionlint_project_model::WorkflowNameEntry;
use actionlint_project_model::WorkflowNameInventory;
use actionlint_project_model::classify_discovered_file;

const WORKFLOWS_DIRECTORY: &str = ".github/workflows";

pub fn read_workflow_name_inventory(
    project: &mut DiscoveredProject,
    file_system: &dyn FileSystem,
) -> Result<(), ProjectBuilderError> {
    let coverage = match project.builder().repository_file_scope() {
        RepositoryFileScope::WholeRepository => WorkflowNameCoverage::EveryWorkflowFile,
        RepositoryFileScope::SuppliedFilesOnly => WorkflowNameCoverage::SuppliedFilesOnly,
    };
    let directory_entries =
        match file_system.read_directory(&project.file_location(WORKFLOWS_DIRECTORY)) {
            Ok(entries) => entries,
            Err(error) if error.is_not_found() => Vec::new(),
            Err(error) => {
                project.builder_mut().record_workflow_name_inventory(
                    WorkflowNameInventory::DirectoryUnreadable {
                        detail: error.to_string(),
                    },
                );
                return Ok(());
            }
        };
    let mut repository_paths: Vec<String> = directory_entries
        .into_iter()
        .filter(|entry| {
            matches!(
                entry.kind,
                DirectoryEntryKind::File | DirectoryEntryKind::SymbolicLink
            )
        })
        .map(|entry| format!("{WORKFLOWS_DIRECTORY}/{}", entry.name))
        .filter(|repository_path| {
            classify_discovered_file(repository_path)
                .is_some_and(|(kind, _)| kind == DocumentKind::Workflow)
        })
        .collect();
    repository_paths.sort();
    let mut entries = Vec::new();
    for repository_path in repository_paths {
        let declaration = match file_system.read_text_file(&project.file_location(&repository_path))
        {
            Ok(text) => {
                let name = location_name(project.root(), &repository_path);
                project
                    .builder_mut()
                    .workflow_name_declaration(&repository_path, name, text)?
            }
            Err(error) => WorkflowNameDeclaration::FileUnreadable {
                detail: error.to_string(),
            },
        };
        entries.push(WorkflowNameEntry {
            repository_path,
            declaration,
        });
    }
    project
        .builder_mut()
        .record_workflow_name_inventory(WorkflowNameInventory::Read { entries, coverage });
    Ok(())
}
