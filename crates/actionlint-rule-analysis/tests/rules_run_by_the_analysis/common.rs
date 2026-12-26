use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::analysis_report::AnalysisReport;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_workflow_documents::model::DocumentKind;

pub const OBSERVED: RuleCode = RuleCode::new("observed", Severity::Warning);

pub fn add_workflow(builder: &mut ProjectBuilder, name: &str, text: &str) -> DocumentId {
    builder
        .add_document(
            name,
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap()
}

pub fn add_action_manifest(builder: &mut ProjectBuilder, name: &str, text: &str) -> DocumentId {
    builder
        .add_document(
            name,
            text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap()
}

pub fn text_at(project: &Project, location: Location) -> String {
    project
        .source(location.source)
        .unwrap()
        .slice(location.span)
        .unwrap()
        .to_owned()
}

pub fn source_name(project: &Project, location: Location) -> String {
    project.source(location.source).unwrap().name().to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedFinding {
    pub rule: String,
    pub document: String,
    pub text: String,
    pub message: String,
}

pub fn observed(rule: &str, document: &str, text: &str, message: &str) -> ObservedFinding {
    ObservedFinding {
        rule: rule.to_owned(),
        document: document.to_owned(),
        text: text.to_owned(),
        message: message.to_owned(),
    }
}

pub fn observed_findings(project: &Project, report: &AnalysisReport) -> Vec<ObservedFinding> {
    report
        .diagnostics
        .iter()
        .map(|diagnostic| ObservedFinding {
            rule: diagnostic.rule().as_str().to_owned(),
            document: source_name(project, diagnostic.origin()),
            text: text_at(project, diagnostic.origin()),
            message: diagnostic.message().to_owned(),
        })
        .collect()
}
