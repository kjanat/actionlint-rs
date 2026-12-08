use actionlint_diagnostic::{Completeness, Diagnostic};
use actionlint_project_model::Project;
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
    let mut diagnostics: Vec<Diagnostic> = project
        .documents()
        .iter()
        .flat_map(|document| document.problems().syntax_diagnostics.iter().cloned())
        .chain(run.diagnostics)
        .collect();
    diagnostics.sort_by(|left, right| {
        (left.origin(), left.rule(), left.code(), left.message()).cmp(&(
            right.origin(),
            right.rule(),
            right.code(),
            right.message(),
        ))
    });
    let completeness = project
        .documents()
        .iter()
        .map(|document| document.problems().completeness.clone())
        .fold(Completeness::complete(), Completeness::combined_with);
    AnalysisReport {
        diagnostics,
        completeness,
        rule_defects: run.defects,
    }
}
