use actionlint_diagnostic::{Completeness, Diagnostic};
use actionlint_project_model::{
    DocumentOrigin, Project, ReferenceUnavailability, UnavailableReference,
};
use actionlint_rule_api::{RuleDefect, RuleSet};
use actionlint_semantic_facts::SemanticFacts;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalysisReport {
    pub diagnostics: Vec<Diagnostic>,
    pub completeness: Completeness,
    pub rule_defects: Vec<RuleDefect>,
}

pub fn analyze(project: &Project, rules: &RuleSet) -> AnalysisReport {
    let facts = SemanticFacts::new(project);
    let run = rules.run(&facts);
    let mut diagnostics: Vec<Diagnostic> = run
        .diagnostics
        .into_iter()
        .filter(|diagnostic| originates_in_project_file(project, diagnostic))
        .collect();
    sort_diagnostics(&mut diagnostics);
    let mut unavailability_reasons: Vec<String> = Vec::new();
    for reason in project
        .unavailable_references()
        .iter()
        .map(unavailability_reason)
    {
        if !unavailability_reasons.contains(&reason) {
            unavailability_reasons.push(reason);
        }
    }
    let completeness = project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
        .map(|document| document.problems().completeness.clone())
        .chain(
            unavailability_reasons
                .into_iter()
                .map(Completeness::incomplete),
        )
        .fold(Completeness::complete(), Completeness::combined_with);
    AnalysisReport {
        diagnostics,
        completeness,
        rule_defects: run.defects,
    }
}

pub fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(|left, right| {
        (left.origin(), left.rule(), left.code(), left.message()).cmp(&(
            right.origin(),
            right.rule(),
            right.code(),
            right.message(),
        ))
    });
}

fn originates_in_project_file(project: &Project, diagnostic: &Diagnostic) -> bool {
    project
        .documents()
        .iter()
        .find(|document| document.source().id() == diagnostic.origin().source)
        .is_none_or(|document| document.origin() == DocumentOrigin::ProjectFile)
}

fn unavailability_reason(unavailable: &UnavailableReference) -> String {
    let reference = &unavailable.reference;
    match &unavailable.reason {
        ReferenceUnavailability::NothingFoundAtReference => format!(
            "\"{reference}\" names no action or workflow file at its ref, so its contract is unknown"
        ),
        ReferenceUnavailability::NotCachedWhileOffline => format!(
            "\"{reference}\" is not in the cache and the check runs offline, so its contract is unknown"
        ),
        ReferenceUnavailability::RetrievalFailed { detail } => {
            format!("\"{reference}\" could not be retrieved, so its contract is unknown: {detail}")
        }
        ReferenceUnavailability::HostNotSupported => format!(
            "\"{reference}\" names a host other than github.com, so its contract is unknown"
        ),
    }
}
