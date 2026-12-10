use actionlint_analysis_engine::AnalysisReport;
use actionlint_diagnostic::{Location, Severity};
use actionlint_project_model::{DocumentId, DocumentKind, DocumentRole, Project, ProjectBuilder};
use actionlint_rule_api::{GithubRunEffect, RuleCode};

pub const OBSERVED: RuleCode = RuleCode {
    name: "observed",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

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
