use actionlint_diagnostic::Diagnostic;
use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::RuleNamespace;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::UnevaluatedPlace;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::UnknownScriptLanguageReason;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleProvider;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleProviderLoader;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleRun;
use actionlint_rule_analysis::external_rule_providers::LoaderThatReportsEachPluginAsUnavailable;
use actionlint_rule_analysis::external_rule_providers::PluginCallFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailureCause;
use actionlint_rule_analysis::external_rule_providers::PluginSupport;
use actionlint_rule_analysis::external_rule_providers::UncheckedScript;
use actionlint_rule_analysis::external_rule_providers::UncheckedScriptReason;
use actionlint_rule_analysis::external_rule_providers::run_external_rule_providers;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::DocumentKind;

struct ProviderWithAFixedRun {
    name: RuleNamespace,
    run_script_rule_ids: Vec<RuleId>,
    run: ExternalRuleRun,
}

impl ExternalRuleProvider for ProviderWithAFixedRun {
    fn name(&self) -> &RuleNamespace {
        &self.name
    }

    fn declarations(&self) -> Vec<RuleDeclaration> {
        Vec::new()
    }

    fn run_script_rule_ids(&self) -> Vec<RuleId> {
        self.run_script_rule_ids.clone()
    }

    fn run(&self, _project: &Project, _shells: &CustomShells) -> ExternalRuleRun {
        self.run.clone()
    }
}

fn rule_of(provider: &str) -> RuleId {
    RuleId::in_namespace(
        &RuleNamespace::new(provider).unwrap(),
        &RuleId::new("rule").unwrap(),
    )
}

fn provider(
    name: &str,
    run_script_rule_ids: Vec<RuleId>,
    run: ExternalRuleRun,
) -> Box<dyn ExternalRuleProvider> {
    Box::new(ProviderWithAFixedRun {
        name: RuleNamespace::new(name).unwrap(),
        run_script_rule_ids,
        run,
    })
}

const FIRST_WORKFLOW: &str = ".github/workflows/first.yml";
const SECOND_WORKFLOW: &str = ".github/workflows/second.yml";

fn project_of_two_workflows() -> Project {
    let mut builder = ProjectBuilder::new();
    for path in [FIRST_WORKFLOW, SECOND_WORKFLOW] {
        builder
            .add_document(
                path,
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    builder.build()
}

fn start_of(project: &Project, document: &str) -> Location {
    let source = project
        .documents()
        .iter()
        .map(|candidate| candidate.source())
        .find(|source| source.name() == document)
        .unwrap();
    Location {
        source: source.id(),
        span: Span::between_offsets_saturating(0, 0),
    }
}

fn run_that_reports_on_both_workflows(project: &Project, provider: &str) -> ExternalRuleRun {
    let documents = [FIRST_WORKFLOW, SECOND_WORKFLOW];
    ExternalRuleRun {
        diagnostics: vec![Diagnostic::new(
            rule_of(provider),
            DiagnosticCode::new("code").unwrap(),
            Severity::Warning,
            start_of(project, FIRST_WORKFLOW),
            "a finding",
        )],
        failures: documents
            .iter()
            .map(|document| PluginFailure {
                plugin: RuleNamespace::new(provider).unwrap(),
                rule: rule_of(provider),
                document: (*document).to_owned(),
                cause: PluginFailureCause::Call(PluginCallFailure::ReturnedError {
                    message: "refused".to_owned(),
                }),
            })
            .collect(),
        unevaluated_places: documents
            .iter()
            .map(|document| UnevaluatedPlace {
                rule: rule_of(provider),
                explanation: "skipped".to_owned(),
                document: (*document).to_owned(),
                location: start_of(project, document),
            })
            .collect(),
        unchecked_scripts: Vec::new(),
    }
}

#[test]
fn failures_and_unevaluated_places_follow_the_documents_and_then_the_providers() {
    let project = project_of_two_workflows();
    let run = run_external_rule_providers(
        &["one", "two"].map(|name| {
            provider(
                name,
                Vec::new(),
                run_that_reports_on_both_workflows(&project, name),
            )
        }),
        &project,
        &CustomShells::default(),
    );
    let one = rule_of("one");
    let two = rule_of("two");
    let expected = [
        (FIRST_WORKFLOW, &one),
        (FIRST_WORKFLOW, &two),
        (SECOND_WORKFLOW, &one),
        (SECOND_WORKFLOW, &two),
    ];
    similar_asserts::assert_eq!(
        actual: run
            .failures
            .iter()
            .map(|failure| (failure.document.as_str(), &failure.rule))
            .collect::<Vec<_>>(),
        expected: expected
    );
    similar_asserts::assert_eq!(
        actual: run
            .unevaluated_places
            .iter()
            .map(|place| (place.document.as_str(), &place.rule))
            .collect::<Vec<_>>(),
        expected: expected
    );
    similar_asserts::assert_eq!(
        actual: run.diagnostics.iter().map(Diagnostic::rule).collect::<Vec<_>>(),
        expected: [&one, &two]
    );
}

#[test]
fn a_script_is_unchecked_when_no_provider_with_a_run_script_rule_reads_it() {
    let project = project_of_two_workflows();
    let unchecked = |reason| UncheckedScript {
        reason,
        location: start_of(&project, FIRST_WORKFLOW),
        step_location: start_of(&project, FIRST_WORKFLOW),
    };
    let in_language = |language: &str| {
        unchecked(UncheckedScriptReason::NoProviderReadsLanguage {
            language: ScriptLanguage::new(language).unwrap(),
        })
    };
    let in_an_unknown_shell = unchecked(UncheckedScriptReason::ScriptLanguageUnknown(
        UnknownScriptLanguageReason::UnknownShell {
            command: "perl {0}".to_owned(),
        },
    ));
    let run_leaving = |unchecked_scripts| ExternalRuleRun {
        unchecked_scripts,
        ..ExternalRuleRun::default()
    };
    let reader_of_bash = provider(
        "bash-reader",
        vec![rule_of("bash-reader")],
        run_leaving(vec![
            in_language("python"),
            in_language("pwsh"),
            in_an_unknown_shell.clone(),
        ]),
    );
    let provider_without_a_script_rule =
        provider("step-reader", Vec::new(), ExternalRuleRun::default());
    let reader_of_python = provider(
        "python-reader",
        vec![rule_of("python-reader")],
        run_leaving(vec![
            in_language("bash"),
            in_language("pwsh"),
            in_an_unknown_shell.clone(),
        ]),
    );
    let run = run_external_rule_providers(
        &[
            reader_of_bash,
            provider_without_a_script_rule,
            reader_of_python,
        ],
        &project,
        &CustomShells::default(),
    );
    similar_asserts::assert_eq!(
        actual: run.unchecked_scripts,
        expected: [in_language("pwsh"), in_an_unknown_shell]
    );
}

#[test]
fn a_host_that_runs_no_plugin_reports_each_plugin_as_unavailable() {
    assert!(matches!(
        LoaderThatReportsEachPluginAsUnavailable.start(),
        Ok(PluginSupport::ReportsEachPluginAsUnavailable)
    ));
}
