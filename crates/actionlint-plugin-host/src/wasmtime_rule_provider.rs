use std::ptr;
use std::sync::Arc;

use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DistinctValues;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::RuleNamespace;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::Project;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleProvider;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleRun;
use actionlint_rule_analysis::external_rule_providers::PluginCallFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailureCause;
use actionlint_rule_analysis::external_rule_providers::UncheckedScript;
use actionlint_rule_analysis::external_rule_providers::UncheckedScriptReason;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_runner::MergedFindings;
use actionlint_workflow_documents::model::AliasUseSite;

use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::host::LoadedPlugin;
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
