use std::sync::Arc;

use actionlint_diagnostic::{Diagnostic, Location, RuleId, RuleNamespace};
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::{DocumentOrigin, Project, UsesLocation};
use actionlint_rule_analysis::external_rule_providers::{
    ExternalRuleProvider, ExternalRuleRun, PluginCallFailure, PluginFailure, PluginFailureCause,
    UncheckedScript, UncheckedScriptReason,
};
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_runner::merged_by_origin;
use actionlint_workflow_documents::model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::host::{LoadedPlugin, PluginHost, PluginRuleSubject};
use crate::occurrences::{ScriptShellOutcome, SubjectOccurrences, plugin_document};
use crate::report_conversion::{diagnostics_from_reports, unevaluated_places_from};

pub(crate) struct WasmtimeRuleProvider {
    pub(crate) host: Arc<PluginHost>,
    pub(crate) plugin: LoadedPlugin,
}

impl ExternalRuleProvider for WasmtimeRuleProvider {
    fn name(&self) -> &RuleNamespace {
        self.plugin.name()
    }

    fn declarations(&self) -> Vec<RuleDeclaration> {
        self.plugin.declarations()
    }

    fn run_script_rule_ids(&self) -> Vec<RuleId> {
        self.plugin
            .rules()
            .iter()
            .filter(|rule| matches!(rule.subject, PluginRuleSubject::RunScript { .. }))
            .map(|rule| rule.declaration.id().clone())
            .collect()
    }

    fn run(&self, project: &Project, shells: &CustomShells) -> ExternalRuleRun {
        run_plugin(&self.host, &self.plugin, project, shells)
    }
}

struct InvocationGroup<'found> {
    called_through: &'found [UsesLocation],
    occurrences: Vec<Occurrence>,
    alias_uses: Vec<AliasUseSite>,
}

pub fn run_plugin(
    host: &PluginHost,
    plugin: &LoadedPlugin,
    project: &Project,
    shells: &CustomShells,
) -> ExternalRuleRun {
    let mut run = ExternalRuleRun::default();
    let collected = SubjectOccurrences::collect(project, shells);
    let script_rule_subjects: Vec<&PluginRuleSubject> = plugin
        .rules()
        .iter()
        .map(|rule| &rule.subject)
        .filter(|subject| matches!(subject, PluginRuleSubject::RunScript { .. }))
        .collect();
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        let input = plugin_document(document);
        if !script_rule_subjects.is_empty() {
            for found in collected.run_scripts_in(document.id()) {
                for outcome in &found.outcomes {
                    let reason = match outcome {
                        ScriptShellOutcome::Language { language, .. } => {
                            if script_rule_subjects
                                .iter()
                                .any(|subject| subject.reads_script_language(language))
                            {
                                continue;
                            }
                            UncheckedScriptReason::NoProviderReadsLanguage {
                                language: language.clone(),
                            }
                        }
                        ScriptShellOutcome::ScriptLanguageUnknown(reason) => {
                            UncheckedScriptReason::ScriptLanguageUnknown(reason.clone())
                        }
                    };
                    let unchecked = UncheckedScript {
                        reason,
                        location: found.shell_location,
                        step_location: found.step_location,
                    };
                    if !run.unchecked_scripts.contains(&unchecked) {
                        run.unchecked_scripts.push(unchecked);
                    }
                }
            }
        }
        for rule in plugin.rules() {
            let mut groups: Vec<InvocationGroup<'_>> = Vec::new();
            for found in collected.in_document(&rule.subject, document.id()) {
                let index = match groups
                    .iter()
                    .position(|group| group.called_through == found.called_through)
                {
                    Some(index) => index,
                    None => {
                        groups.push(InvocationGroup {
                            called_through: found.called_through,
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
                    unevaluated_places_from(
                        &rule.declaration,
                        document.source(),
                        result.unevaluated,
                    )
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
                    if !run.unevaluated_places.contains(&note) {
                        run.unevaluated_places.push(note);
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
    run.diagnostics = merged_by_origin(run.diagnostics);
    run
}
