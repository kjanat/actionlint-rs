use actionlint_diagnostic::{Diagnostic, Location, SkippedRuleNote};
use actionlint_project_model::{DocumentOrigin, Project, UsesLocation};
use actionlint_rule_api::merged_by_origin;
use actionlint_workflow_model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::failures::{PluginCallFailure, PluginFailure, PluginFailureCause};
use crate::host::{LoadedPlugin, PluginHost};
use crate::occurrences::{SubjectOccurrences, plugin_document};
use crate::report_conversion::{diagnostics_from_reports, skipped_notes_from};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PluginRun {
    pub diagnostics: Vec<Diagnostic>,
    pub failures: Vec<PluginFailure>,
    pub skipped_notes: Vec<SkippedRuleNote>,
}

struct InvocationGroup<'found> {
    called_through: &'found [UsesLocation],
    occurrences: Vec<Occurrence>,
    alias_uses: Vec<AliasUseSite>,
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
                let mut groups: Vec<InvocationGroup<'_>> = Vec::new();
                for found in collected.in_document(rule.subject, document.id()) {
                    let index = match groups
                        .iter()
                        .position(|group| group.called_through == found.called_through.as_slice())
                    {
                        Some(index) => index,
                        None => {
                            groups.push(InvocationGroup {
                                called_through: &found.called_through,
                                occurrences: Vec::new(),
                                alias_uses: Vec::new(),
                            });
                            groups.len() - 1
                        }
                    };
                    groups[index].occurrences.push(found.occurrence.clone());
                    groups[index].alias_uses.extend_from_slice(found.alias_uses);
                }
                for group in groups {
                    let failure = |cause| PluginFailure {
                        plugin: plugin.name().clone(),
                        rule: rule.declaration.id().clone(),
                        document: input.path.clone(),
                        cause,
                    };
                    let result = match host.check(plugin, rule, &input, &group.occurrences) {
                        Ok(result) => result,
                        Err(call_failure) => {
                            run.failures
                                .push(failure(PluginFailureCause::Call(call_failure)));
                            continue;
                        }
                    };
                    let converted = diagnostics_from_reports(
                        &rule.declaration,
                        document.source(),
                        &group.alias_uses,
                        result.reports,
                    )
                    .and_then(|diagnostics| {
                        skipped_notes_from(&rule.declaration, document.source(), result.skipped)
                            .map(|notes| (diagnostics, notes))
                    });
                    let (diagnostics, notes) = match converted {
                        Ok(converted) => converted,
                        Err(violation) => {
                            run.failures
                                .push(failure(PluginFailureCause::ProtocolViolation(violation)));
                            continue;
                        }
                    };
                    let calls: Vec<Location> = group
                        .called_through
                        .iter()
                        .map(|call| Location {
                            source: call.document.source(),
                            span: call.span,
                        })
                        .collect();
                    run.diagnostics
                        .extend(diagnostics.into_iter().map(|diagnostic| {
                            calls
                                .iter()
                                .copied()
                                .fold(diagnostic, Diagnostic::with_reported_through)
                        }));
                    for note in notes {
                        if !run.skipped_notes.contains(&note) {
                            run.skipped_notes.push(note);
                        }
                    }
                    if let Some(message) = result.failure {
                        run.failures.push(failure(PluginFailureCause::Call(
                            PluginCallFailure::ReturnedError { message },
                        )));
                    }
                }
            }
        }
    }
    run.diagnostics = merged_by_origin(run.diagnostics);
    run
}
