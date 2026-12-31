use std::ptr;
use std::sync::Arc;

use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::RuleNamespace;
use actionlint_linter::declarations::RuleDeclaration;
use actionlint_linter::external::ExternalRuleProvider;
use actionlint_linter::external::ExternalRuleRun;
use actionlint_linter::external::PluginCallFailure;
use actionlint_linter::external::PluginFailure;
use actionlint_linter::external::PluginFailureCause;
use actionlint_linter::external::UncheckedScript;
use actionlint_linter::external::UncheckedScriptReason;
use actionlint_linter::runner::MergedFindings;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use actionlint_semantic::UsesLocation;
use actionlint_semantic::shells::CustomShells;
use actionlint_workflow::model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::host::LoadedPlugin;
use crate::host::LoadedPluginRule;
use crate::host::PluginHost;
use crate::host::PluginRuleSubject;
use crate::occurrences::ScriptShellOutcome;
use crate::occurrences::SubjectOccurrences;
use crate::occurrences::plugin_document;
use crate::report_conversion::findings_from_reports;
use crate::report_conversion::unevaluated_places_from;

pub(crate) struct WasmtimeRuleProvider {
    pub(crate) host: Arc<PluginHost>,
    pub(crate) plugin: LoadedPlugin,
}

/// A rule without codes can inspect scripts but cannot report findings about them.
fn script_checks(plugin: &LoadedPlugin) -> impl Iterator<Item = &LoadedPluginRule> {
    plugin.rules().iter().filter(|rule| {
        matches!(rule.subject, PluginRuleSubject::RunScript { .. })
            && (!rule.declaration.codes().is_empty()
                || !rule.declaration.code_families().is_empty())
    })
}

impl ExternalRuleProvider for WasmtimeRuleProvider {
    fn name(&self) -> &RuleNamespace {
        self.plugin.name()
    }

    fn declarations(&self) -> Vec<RuleDeclaration> {
        self.plugin.declarations()
    }

    fn run_script_rule_ids(&self) -> Vec<RuleId> {
        script_checks(&self.plugin)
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
    alias_scopes: Vec<&'found [AliasUseSite]>,
    alias_uses: Vec<AliasUseSite>,
}

pub fn run_plugin(
    host: &PluginHost,
    plugin: &LoadedPlugin,
    project: &Project,
    shells: &CustomShells,
) -> ExternalRuleRun {
    let mut run = ExternalRuleRun::default();
    let mut unchecked_scripts = DistinctValues::default();
    let mut unevaluated_places = DistinctValues::default();
    let collected = SubjectOccurrences::collect(project, shells);
    let script_rule_subjects: Vec<&PluginRuleSubject> =
        script_checks(plugin).map(|rule| &rule.subject).collect();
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
                    unchecked_scripts.add(UncheckedScript {
                        reason,
                        location: found.shell_location,
                        step_location: found.step_location,
                    });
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
                            alias_scopes: Vec::new(),
                            alias_uses: Vec::new(),
                        });
                        groups.len() - 1
                    }
                };
                let group = &mut groups[index];
                group.occurrences.push(found.occurrence.clone());
                let same_scope = |scope: &&[AliasUseSite]| ptr::eq(*scope, found.alias_uses);
                if !group.alias_scopes.iter().rev().any(same_scope) {
                    group.alias_scopes.push(found.alias_uses);
                    group.alias_uses.extend_from_slice(found.alias_uses);
                }
            }
            let mut merged_findings = MergedFindings::default();
            for group in &groups {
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
                let converted = findings_from_reports(
                    &rule.declaration,
                    document.source(),
                    &group.alias_uses,
                    result.reports,
                )
                .and_then(|reported_findings| {
                    unevaluated_places_from(
                        &rule.declaration,
                        document.source(),
                        result.unevaluated,
                    )
                    .map(|notes| (reported_findings, notes))
                });
                let (reported_findings, notes) = match converted {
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
                for mut finding in reported_findings {
                    finding.diagnostic = calls
                        .iter()
                        .copied()
                        .fold(finding.diagnostic, Diagnostic::with_reported_through);
                    merged_findings.add(finding);
                }
                for note in notes {
                    unevaluated_places.add(note);
                }
                if let Some(message) = result.failure {
                    run.failures.push(failure(PluginFailureCause::Call(
                        PluginCallFailure::ReturnedError { message },
                    )));
                }
            }
            run.diagnostics.extend(merged_findings.into_diagnostics());
        }
    }
    run.unchecked_scripts = unchecked_scripts.into_vec();
    run.unevaluated_places = unevaluated_places.into_vec();
    run
}
