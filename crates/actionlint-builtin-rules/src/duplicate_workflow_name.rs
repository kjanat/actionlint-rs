use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_project_model::DeclaredWorkflowName;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::WorkflowNameCoverage;
use actionlint_project_model::WorkflowNameDeclaration;
use actionlint_project_model::WorkflowNameInventory;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::WorkflowFile;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Workflow;

pub struct DuplicateWorkflowName;

pub const WORKFLOW_NAME_USED_TWICE: RuleCode =
    RuleCode::new("workflow-name-used-twice", Severity::Warning);

impl Rule for DuplicateWorkflowName {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "duplicate-workflow-name",
        "Report workflows in the workflows directory that share a name, ignoring case",
        &[&WORKFLOW_NAME_USED_TWICE],
    );

    /// A workflow_run filter names workflows by name:
    /// <https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_run>
    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let own_document = context.scope().document;
        if own_document.role() != DocumentRole::WorkflowInWorkflowsDirectory {
            return;
        }
        let Some(name) = literal_name(subject) else {
            return;
        };
        let project = context.project();
        let (entries, coverage) = match project.workflow_name_inventory() {
            WorkflowNameInventory::Read { entries, coverage } => (entries, *coverage),
            WorkflowNameInventory::NotRead => {
                report.report_unevaluated_place(
                    name.span,
                    format!(
                        "cannot check the workflow name \"{}\", and the check did not read the workflows directory",
                        name.value
                    ),
                );
                return;
            }
            WorkflowNameInventory::DirectoryUnreadable { detail } => {
                report.report_unevaluated_place(
                    name.span,
                    format!(
                        "cannot check the workflow name \"{}\", and the workflows directory could not be read: {detail}",
                        name.value
                    ),
                );
                return;
            }
        };
        let own_path = project.document_repository_path(own_document.id());
        let own_source = own_document.source().id();
        let mut others: Vec<(String, Location)> = Vec::new();
        let mut undetermined: Vec<String> = Vec::new();
        for entry in entries {
            let path = entry.repository_path.as_str();
            match &entry.declaration {
                WorkflowNameDeclaration::Read { source, .. }
                    if *source == own_source || own_path == Some(path) => {}
                WorkflowNameDeclaration::Read {
                    source,
                    name: DeclaredWorkflowName::Literal { value, span },
                } => {
                    if value.to_lowercase() != name.value.to_lowercase() {
                        continue;
                    }
                    let description = if *value == name.value {
                        format!("\"{path}\"")
                    } else {
                        format!("\"{path}\" (as \"{value}\")")
                    };
                    let location = Location {
                        source: *source,
                        span: *span,
                    };
                    others.push((description, location));
                }
                WorkflowNameDeclaration::Read {
                    name: DeclaredWorkflowName::WithoutName,
                    ..
                } => {}
                WorkflowNameDeclaration::Read {
                    name: DeclaredWorkflowName::NotParsed,
                    ..
                } => undetermined.push(format!("\"{path}\", which the check could not parse")),
                WorkflowNameDeclaration::FileUnreadable { .. } if own_path == Some(path) => {}
                WorkflowNameDeclaration::FileUnreadable { detail } => {
                    undetermined.push(format!("\"{path}\", which could not be read: {detail}"));
                }
            }
        }
        if !undetermined.is_empty() {
            report.report_unevaluated_place(
                name.span,
                format!(
                    "cannot compare the workflow name \"{}\" with the name of {}",
                    name.value,
                    undetermined.join(", ")
                ),
            );
        }
        if coverage == WorkflowNameCoverage::SuppliedFilesOnly {
            report.report_unevaluated_place(
                name.span,
                format!(
                    "can compare the workflow name \"{}\" with the supplied workflow files only",
                    name.value
                ),
            );
        }
        if others.is_empty() {
            return;
        }
        others.sort();
        let descriptions: Vec<&str> = others
            .iter()
            .map(|(description, _)| description.as_str())
            .collect();
        let related_locations: Vec<Location> =
            others.iter().map(|(_, location)| *location).collect();
        report.report_with_related_locations(
            &WORKFLOW_NAME_USED_TWICE,
            name.span,
            &related_locations,
            DiagnosticWording::stating(format!(
                "workflow name \"{}\" is also used by {}",
                name.value,
                descriptions.join(", ")
            )),
        );
    }
}

fn literal_name(workflow: &Workflow) -> Option<&Spanned<String>> {
    workflow.name.as_ref().filter(|name| !name.value.is_empty())
}
