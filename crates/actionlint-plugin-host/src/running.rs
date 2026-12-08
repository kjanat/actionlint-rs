use actionlint_diagnostic::Diagnostic;
use actionlint_project_model::{DocumentOrigin, Project};
use actionlint_workflow_model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::failures::{PluginFailure, PluginFailureCause};
use crate::host::{LoadedPlugin, PluginHost};
use crate::occurrences::{SubjectOccurrences, plugin_document};
use crate::report_conversion::diagnostics_from_reports;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PluginRun {
    pub diagnostics: Vec<Diagnostic>,
    pub failures: Vec<PluginFailure>,
}

pub fn run_plugins(host: &PluginHost, plugins: &[LoadedPlugin], project: &Project) -> PluginRun {
    let mut run = PluginRun::default();
    if plugins.is_empty() {
        return run;
    }
    let collected = SubjectOccurrences::collect(project);
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        let input = plugin_document(document);
        for plugin in plugins {
            for rule in plugin.rules() {
                let mut occurrences: Vec<Occurrence> = Vec::new();
                let mut alias_uses: Vec<AliasUseSite> = Vec::new();
                for found in collected.in_document(rule.subject, document.id()) {
                    occurrences.push(found.occurrence.clone());
                    alias_uses.extend_from_slice(found.alias_uses);
                }
                if occurrences.is_empty() {
                    continue;
                }
                let failure = |cause| PluginFailure {
                    plugin: plugin.name().clone(),
                    rule: rule.declaration.id().clone(),
                    document: input.path.clone(),
                    cause,
                };
                let reports = match host.check(plugin, rule, &input, &occurrences) {
                    Ok(reports) => reports,
                    Err(call_failure) => {
                        run.failures
                            .push(failure(PluginFailureCause::Call(call_failure)));
                        continue;
                    }
                };
                match diagnostics_from_reports(
                    &rule.declaration,
                    document.source(),
                    &alias_uses,
                    reports,
                ) {
                    Ok(diagnostics) => run.diagnostics.extend(diagnostics),
                    Err(violation) => run
                        .failures
                        .push(failure(PluginFailureCause::ContractViolation(violation))),
                }
            }
        }
    }
    run
}
