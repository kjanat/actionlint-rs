use actionlint_diagnostic::Severity;
use actionlint_project_model::{DocumentRole, ProjectDocument};
use actionlint_rule_api::{Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowFile};
use actionlint_workflow_model::{Spanned, Workflow};

pub struct DuplicateWorkflowName;

pub const WORKFLOW_NAME_USED_TWICE: RuleCode = RuleCode {
    name: "workflow-name-used-twice",
    default_severity: Severity::Warning,
};

impl Rule for DuplicateWorkflowName {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "duplicate-workflow-name",
        description: "Report workflows in the workflows directory that share a name, ignoring case",
        codes: &[&WORKFLOW_NAME_USED_TWICE],
    };

    // A workflow_run filter names workflows by name: https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_run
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
        let Some(name) = literal_name(own_document, subject) else {
            return;
        };
        let mut others: Vec<String> = context
            .project()
            .documents()
            .iter()
            .filter(|document| {
                document.id() != own_document.id()
                    && document.role() == DocumentRole::WorkflowInWorkflowsDirectory
            })
            .filter_map(|document| {
                let other = literal_name(document, document.workflow()?)?;
                if !other.value.to_lowercase().eq(&name.value.to_lowercase()) {
                    return None;
                }
                let file = document.source().name();
                Some(if other.value == name.value {
                    format!("\"{file}\"")
                } else {
                    format!("\"{file}\" (as \"{}\")", other.value)
                })
            })
            .collect();
        if others.is_empty() {
            return;
        }
        others.sort();
        report.report(
            &WORKFLOW_NAME_USED_TWICE,
            name.span,
            format!(
                "workflow name \"{}\" is also used by {}, and the Actions tab and workflow_run filters cannot tell these workflows apart; give each workflow its own name",
                name.value,
                others.join(", ")
            ),
        );
    }
}

fn literal_name<'project>(
    document: &ProjectDocument,
    workflow: &'project Workflow,
) -> Option<&'project Spanned<String>> {
    let name = workflow.name.as_ref()?;
    let written_with_expression = document
        .source()
        .slice(name.span)
        .is_none_or(|text| text.contains("${{"));
    (!written_with_expression).then_some(name)
}
