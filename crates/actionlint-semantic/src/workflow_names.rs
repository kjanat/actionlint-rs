use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;

use crate::documents::ProjectDocument;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WorkflowNameInventory {
    #[default]
    NotRead,
    Read {
        entries: Vec<WorkflowNameEntry>,
        coverage: WorkflowNameCoverage,
    },
    DirectoryUnreadable {
        detail: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowNameCoverage {
    EveryWorkflowFile,
    SuppliedFilesOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowNameEntry {
    pub repository_path: String,
    pub declaration: WorkflowNameDeclaration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowNameDeclaration {
    Read {
        source: SourceId,
        name: DeclaredWorkflowName,
    },
    FileUnreadable {
        detail: String,
    },
}

/// GitHub shows the path of a workflow file that declares no name. A name written as one string
/// literal expression is the string it holds.
///
/// - [Workflow syntax, `name`][name]
///
/// GitHub named the run of `name: ${{ 'probe-literal-name' }}` `probe-literal-name`.
///
/// [name]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#name
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclaredWorkflowName {
    WithoutName,
    Literal { value: String, span: Span },
    NotParsed,
}

impl DeclaredWorkflowName {
    pub(crate) fn of_document(document: &ProjectDocument) -> Self {
        let Some(workflow) = document.workflow() else {
            return Self::NotParsed;
        };
        let Some(name) = &workflow.name else {
            return Self::WithoutName;
        };
        if name.value.is_empty() {
            Self::WithoutName
        } else {
            Self::Literal {
                value: name.value.clone(),
                span: name.span,
            }
        }
    }
}
