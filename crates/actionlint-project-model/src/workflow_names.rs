use actionlint_source_text::{SourceId, Span};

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
/// - `name: ${{ 'probe-literal-name' }}`, and GitHub named the run `probe-literal-name`: the
///   workflow ran ([probe file][literal-name-probe], [run][literal-name-run])
///
/// [name]: https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#name
/// [literal-name-probe]: https://github.com/kjanat/action-ref-lab/blob/54c1ea05b0e338bcaccd33bfa19aded292234413/.github/workflows/probe-workflow-name-from-a-literal-expression.yml
/// [literal-name-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326958374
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
