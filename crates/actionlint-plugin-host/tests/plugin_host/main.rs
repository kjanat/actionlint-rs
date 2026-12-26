use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use actionlint_compiled_plugin_components_for_tests::CompiledPluginComponent;
use actionlint_compiled_plugin_components_for_tests::host_protocol_probe_plugin_component;
use actionlint_compiled_plugin_components_for_tests::step_name_required_plugin_component;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_plugin_host::CompiledComponentStorage;
use actionlint_plugin_host::LoadedPlugin;
use actionlint_plugin_host::PluginComponent;
use actionlint_plugin_host::PluginHost;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::run_plugin;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::host_ports::RemoteFileLocation;
use actionlint_project_model::host_ports::RemoteRepository;
use actionlint_project_model::host_ports::RemoteRepositoryHost;
use actionlint_project_model::host_ports::RemoteRevision;
use actionlint_project_model::step_shells::CustomShell;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_rule_analysis::external_rule_providers::ExternalRuleRun;
use actionlint_rule_analysis::external_rule_providers::HostPluginInterface;
use actionlint_rule_analysis::external_rule_providers::PluginCallFailure;
use actionlint_rule_analysis::external_rule_providers::PluginFailureCause;
use actionlint_rule_analysis::external_rule_providers::PluginLoadError;
use actionlint_rule_analysis::external_rule_providers::PluginProtocolViolation;
use actionlint_rule_analysis::external_rule_providers::run_external_rule_providers;
use actionlint_workflow_documents::model::DocumentKind;

fn file_on_github(repository: &str, path: &str, git_ref: &str) -> RemoteFileLocation {
    let (owner, name) = repository.split_once('/').unwrap();
    RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: owner.to_owned(),
                name: name.to_owned(),
            },
            git_ref: git_ref.to_owned(),
        },
        path: path.to_owned(),
    }
}

fn host_with(limits: PluginLimits) -> PluginHost {
    PluginHost::new(limits, CompiledComponentStorage::ProcessMemory).unwrap()
}

fn host_with_cache_directory(directory: &Path) -> PluginHost {
    PluginHost::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
            directory: directory.to_path_buf(),
        },
    )
    .unwrap()
}

fn fresh_directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    match fs::remove_dir_all(&directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    directory
}

fn load(
    host: &PluginHost,
    component: CompiledPluginComponent,
) -> Result<LoadedPlugin, PluginLoadError> {
    host.load(PluginComponent {
        display_name: component.file_name(),
        bytes: &component.bytes(),
    })
}

fn workflow_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.build()
}

fn run_misbehaving(limits: PluginLimits, text: &str) -> ExternalRuleRun {
    let host = host_with(limits);
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    run_plugin(
        &host,
        &plugin,
        &workflow_project(text),
        &CustomShells::default(),
    )
}

fn only_failure_cause(run: &ExternalRuleRun) -> &PluginFailureCause {
    similar_asserts::assert_eq!(actual: run.diagnostics, expected: []);
    let [failure] = run.failures.as_slice() else {
        panic!("{:?}", run.failures);
    };
    similar_asserts::assert_eq!(actual: failure.plugin.as_str(), expected: "misbehaving");
    similar_asserts::assert_eq!(actual: failure.rule.as_str(), expected: "misbehaving:misbehave");
    similar_asserts::assert_eq!(actual: failure.document, expected: ".github/workflows/ci.yml");
    &failure.cause
}

fn rule_ids(run: &ExternalRuleRun) -> Vec<&str> {
    run.diagnostics
        .iter()
        .map(|diagnostic| diagnostic.rule().as_str())
        .collect()
}

const UNNAMED_STEP_WORKFLOW: &str = include_str!("fixtures/unnamed-step-workflow.yml");

#[test]
fn the_example_plugin_reports_an_unnamed_step_with_a_namespaced_rule_id() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, step_name_required_plugin_component()).unwrap();
    similar_asserts::assert_eq!(actual: plugin.name().as_str(), expected: "example");
    let declarations = plugin.declarations();
    similar_asserts::assert_eq!(actual: declarations.len(), expected: 1);
    similar_asserts::assert_eq!(actual: declarations[0].id().as_str(), expected: "example:step-name-required");
    similar_asserts::assert_eq!(actual: declarations[0].subject(), expected: "Step");
    similar_asserts::assert_eq!(actual: plugin.rules()[0].local_id, expected: "step-name-required");
    let project = workflow_project(UNNAMED_STEP_WORKFLOW);
    let run = run_plugin(&host, &plugin, &project, &CustomShells::default());
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let [diagnostic] = run.diagnostics.as_slice() else {
        panic!("{:?}", run.diagnostics);
    };
    similar_asserts::assert_eq!(actual: diagnostic.rule().as_str(), expected: "example:step-name-required");
    similar_asserts::assert_eq!(actual: diagnostic.code().as_str(), expected: "missing-step-name");
    similar_asserts::assert_eq!(actual: diagnostic.severity(), expected: Severity::Warning);
    similar_asserts::assert_eq!(actual: diagnostic.message(), expected: "step has no name");
    similar_asserts::assert_eq!(
        actual: diagnostic.help(),
        expected: Some(r#"add a "name" key that says what the step does"#)
    );
    let source = project.documents()[0].source();
    similar_asserts::assert_eq!(
        actual: source.slice(diagnostic.origin().span),
        expected: Some("run: echo unnamed")
    );
}

#[test]
fn a_host_compiles_each_distinct_component_once() {
    let host = host_with(PluginLimits::default());
    similar_asserts::assert_eq!(actual: host.compilation_count(), expected: 0);
    let first = load(&host, step_name_required_plugin_component()).unwrap();
    let second = load(&host, step_name_required_plugin_component()).unwrap();
    similar_asserts::assert_eq!(actual: host.compilation_count(), expected: 1);
    let misbehaving = load(&host, host_protocol_probe_plugin_component()).unwrap();
    similar_asserts::assert_eq!(actual: host.compilation_count(), expected: 2);
    similar_asserts::assert_eq!(actual: misbehaving.name().as_str(), expected: "misbehaving");
    let not_a_component = host.load(PluginComponent {
        display_name: "not-a-component.wasm",
        bytes: b"not a component",
    });
    let Err(PluginLoadError::Compilation { component, .. }) = not_a_component else {
        panic!("{:?}", not_a_component.err());
    };
    similar_asserts::assert_eq!(actual: component, expected: "not-a-component.wasm");
    similar_asserts::assert_eq!(actual: host.compilation_count(), expected: 3);
    let run = run_plugin(
        &host,
        &second,
        &workflow_project(UNNAMED_STEP_WORKFLOW),
        &CustomShells::default(),
    );
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    similar_asserts::assert_eq!(
        actual: rule_ids(&run),
        expected: ["example:step-name-required"]
    );
    similar_asserts::assert_eq!(actual: first.name().as_str(), expected: "example");
}

#[test]
fn a_later_host_over_the_same_cache_directory_loads_the_component_without_compiling_it() {
    let directory = fresh_directory("plugin-host-compiled-code-directory");
    let first_host = host_with_cache_directory(&directory);
    load(&first_host, step_name_required_plugin_component()).unwrap();
    similar_asserts::assert_eq!(
        actual: (
            first_host.compilation_count(),
            first_host.load_from_cache_directory_count()
        ),
        expected: (1, 0)
    );
    let second_host = host_with_cache_directory(&directory);
    let plugin = load(&second_host, step_name_required_plugin_component()).unwrap();
    similar_asserts::assert_eq!(
        actual: (
            second_host.compilation_count(),
            second_host.load_from_cache_directory_count()
        ),
        expected: (0, 1)
    );
    let run = run_plugin(
        &second_host,
        &plugin,
        &workflow_project(UNNAMED_STEP_WORKFLOW),
        &CustomShells::default(),
    );
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    similar_asserts::assert_eq!(
        actual: rule_ids(&run),
        expected: ["example:step-name-required"]
    );
}

#[test]
fn an_unusable_cache_directory_leaves_compilation_working() {
    let parent = fresh_directory("plugin-host-unusable-compiled-code-directory");
    fs::create_dir_all(&parent).unwrap();
    let file_in_the_way = parent.join("regular-file");
    fs::write(&file_in_the_way, b"").unwrap();
    let host = host_with_cache_directory(&file_in_the_way);
    let plugin = load(&host, step_name_required_plugin_component()).unwrap();
    similar_asserts::assert_eq!(actual: plugin.name().as_str(), expected: "example");
    similar_asserts::assert_eq!(actual: fs::read(&file_in_the_way).unwrap(), expected: b"");
    let relative = host_with_cache_directory(Path::new("relative-compiled-code-directory"));
    load(&relative, step_name_required_plugin_component()).unwrap();
    assert!(!Path::new("relative-compiled-code-directory").exists());
    fs::remove_dir_all(&parent).unwrap();
}

#[test]
fn no_plugins_and_documents_from_other_repositories_cost_no_plugin_call() {
    let host = host_with(PluginLimits::default());
    similar_asserts::assert_eq!(
        actual: run_external_rule_providers(&[], &workflow_project("on: push\n"), &CustomShells::default()),
        expected: ExternalRuleRun::default()
    );
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    let mut builder = ProjectBuilder::new();
    builder
        .add_remote_document(
            &file_on_github("owner/repository", ".github/workflows/reusable.yml", "v1"),
            include_str!(
                "fixtures/no-plugins-and-documents-from-other-repositories-cost-no-plugin-call.yml"
            ),
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    similar_asserts::assert_eq!(
        actual: run_plugin(&host, &plugin, &builder.build(), &CustomShells::default()),
        expected: ExternalRuleRun::default()
    );
}

#[test]
fn a_plugin_report_on_a_document_becomes_a_diagnostic_with_its_declared_severity() {
    let run = run_misbehaving(PluginLimits::default(), "on: push\n");
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let [diagnostic] = run.diagnostics.as_slice() else {
        panic!("{:?}", run.diagnostics);
    };
    similar_asserts::assert_eq!(actual: diagnostic.rule().as_str(), expected: "misbehaving:misbehave");
    similar_asserts::assert_eq!(actual: diagnostic.code().as_str(), expected: "declared-code");
    similar_asserts::assert_eq!(actual: diagnostic.severity(), expected: Severity::Error);
}

#[test]
fn a_plugin_reports_a_code_of_its_declared_code_family_with_the_severity_of_the_finding() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    let project = workflow_project("on: push # plugin-wrapped-tool-finding\n");
    let run = run_plugin(&host, &plugin, &project, &CustomShells::default());
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let source = project.documents()[0].source();
    let wrapped_tool_findings: Vec<(&str, Severity, Option<&str>)> = run
        .diagnostics
        .iter()
        .filter(|diagnostic| {
            diagnostic.rule().as_str() == "misbehaving:report-wrapped-tool-findings"
        })
        .map(|diagnostic| {
            (
                diagnostic.code().as_str(),
                diagnostic.severity(),
                source.slice(diagnostic.origin().span),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: wrapped_tool_findings,
        expected: [(
            "PYI044",
            Severity::Information,
            Some("plugin-wrapped-tool-finding")
        )]
    );
}

#[test]
fn a_job_rule_of_a_plugin_receives_each_job() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    let project = workflow_project(include_str!(
        "fixtures/a-job-rule-of-a-plugin-receives-each-job.yml"
    ));
    let run = run_plugin(&host, &plugin, &project, &CustomShells::default());
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let source = project.documents()[0].source();
    let reported_jobs: Vec<(&str, Severity, Option<&str>)> = run
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "misbehaving:report-marked-job")
        .map(|diagnostic| {
            (
                diagnostic.code().as_str(),
                diagnostic.severity(),
                source.slice(diagnostic.origin().span),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: reported_jobs,
        expected: [
            ("marked-job", Severity::Warning, Some("plugin-marked-build")),
            ("marked-job", Severity::Warning, Some("plugin-marked-deploy")),
        ]
    );
}

#[test]
fn a_fix_reported_by_a_plugin_arrives_as_a_fix_on_the_diagnostic() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    let project = workflow_project(include_str!(
        "fixtures/a-fix-reported-by-a-plugin-arrives-as-a-fix-on-the-diagnostic.yml"
    ));
    let run = run_plugin(&host, &plugin, &project, &CustomShells::default());
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let source = project.documents()[0].source();
    let edits_of_fixes: Vec<(&str, FixApplicability, Option<&str>, &str)> = run
        .diagnostics
        .iter()
        .flat_map(|diagnostic| diagnostic.fixes())
        .flat_map(|fix| {
            fix.edits().iter().map(|edit| {
                (
                    fix.title(),
                    fix.applicability(),
                    source.slice(edit.location.span),
                    edit.replacement.as_str(),
                )
            })
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: edits_of_fixes,
        expected: [(
            "Mark the fix as applied",
            FixApplicability::NeedsReview,
            Some("plugin-fix"),
            "plugin-fixed",
        )]
    );
}

#[test]
fn a_trap_is_a_plugin_failure() {
    let run = run_misbehaving(
        PluginLimits::default(),
        include_str!("fixtures/a-trap-is-a-plugin-failure.yml"),
    );
    let cause = only_failure_cause(&run);
    let PluginFailureCause::Call(PluginCallFailure::Trapped { .. }) = cause else {
        panic!("{cause:?}");
    };
}

#[test]
fn a_panic_is_a_trap_that_carries_what_the_plugin_wrote_to_standard_error() {
    let run = run_misbehaving(
        PluginLimits::default(),
        include_str!(
            "fixtures/a-panic-is-a-trap-that-carries-what-the-plugin-wrote-to-standard-error.yml"
        ),
    );
    let PluginFailureCause::Call(PluginCallFailure::Trapped { standard_error, .. }) =
        only_failure_cause(&run)
    else {
        panic!("{:?}", run.failures);
    };
    similar_asserts::assert_eq!(
        actual: standard_error
            .lines()
            .find(|line| *line == "the plugin panics on this document"),
        expected: Some("the plugin panics on this document")
    );
}

#[test]
fn a_plugin_that_fails_after_a_report_keeps_the_report_and_is_a_plugin_failure() {
    let run = run_misbehaving(
        PluginLimits::default(),
        include_str!(
            "fixtures/a-plugin-that-fails-after-a-report-keeps-the-report-and-is-a-plugin-failure.yml"
        ),
    );
    similar_asserts::assert_eq!(actual: rule_ids(&run), expected: ["misbehaving:misbehave"]);
    let failures: Vec<&PluginFailureCause> =
        run.failures.iter().map(|failure| &failure.cause).collect();
    similar_asserts::assert_eq!(
        actual: failures,
        expected: [&PluginFailureCause::Call(PluginCallFailure::ReturnedError {
            message: "the plugin stops after one report".to_owned()
        })]
    );
}

#[test]
fn an_unevaluated_span_of_a_plugin_becomes_an_unevaluated_place() {
    let project = workflow_project(include_str!(
        "fixtures/an-unevaluated-span-of-a-plugin-becomes-an-unevaluated-place.yml"
    ));
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    let run = run_plugin(&host, &plugin, &project, &CustomShells::default());
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    similar_asserts::assert_eq!(actual: run.diagnostics, expected: []);
    let source = project.documents()[0].source();
    let notes: Vec<(&str, &str, &str, Option<&str>)> = run
        .unevaluated_places
        .iter()
        .map(|note| {
            (
                note.rule.as_str(),
                note.explanation.as_str(),
                note.document.as_str(),
                source.slice(note.location.span),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: notes,
        expected: [(
            "misbehaving:misbehave",
            "cannot check a document that asks to be skipped",
            ".github/workflows/ci.yml",
            Some("plugin-skip")
        )]
    );
}

#[test]
fn a_plugin_receives_its_options_as_json_text() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, host_protocol_probe_plugin_component())
        .unwrap()
        .with_options(r#"{"level":2}"#.to_owned());
    let run = run_plugin(
        &host,
        &plugin,
        &workflow_project("on: push # plugin-options\n"),
        &CustomShells::default(),
    );
    let received: Vec<&str> = run
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == "misbehaving:report-options")
        .map(|diagnostic| diagnostic.message())
        .collect();
    similar_asserts::assert_eq!(actual: received, expected: [r#"{"level":2}"#]);
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    similar_asserts::assert_eq!(actual: plugin.options(), expected: "{}");
}

#[test]
fn a_call_past_its_deadline_is_interrupted() {
    let limits = PluginLimits {
        call_deadline: Duration::from_millis(200),
        ..PluginLimits::default()
    };
    let run = run_misbehaving(
        limits,
        include_str!("fixtures/a-call-past-its-deadline-is-interrupted.yml"),
    );
    similar_asserts::assert_eq!(
        actual: only_failure_cause(&run),
        expected: &PluginFailureCause::Call(PluginCallFailure::DeadlineExceeded {
            deadline: Duration::from_millis(200)
        })
    );
}

#[test]
fn a_call_past_its_memory_limit_fails_with_the_limit() {
    let limits = PluginLimits {
        memory_bytes: 32 << 20,
        ..PluginLimits::default()
    };
    let run = run_misbehaving(
        limits,
        include_str!("fixtures/a-call-past-its-memory-limit-fails-with-the-limit.yml"),
    );
    similar_asserts::assert_eq!(
        actual: only_failure_cause(&run),
        expected: &PluginFailureCause::Call(PluginCallFailure::MemoryLimitExceeded {
            limit_bytes: 32 << 20
        })
    );
}

#[test]
fn an_error_returned_by_the_plugin_is_a_plugin_failure() {
    let run = run_misbehaving(
        PluginLimits::default(),
        include_str!("fixtures/an-error-returned-by-the-plugin-is-a-plugin-failure.yml"),
    );
    similar_asserts::assert_eq!(
        actual: only_failure_cause(&run),
        expected: &PluginFailureCause::Call(PluginCallFailure::ReturnedError {
            message: "the plugin refuses this document".to_owned()
        })
    );
}

#[test]
fn reports_that_break_the_plugin_protocol_are_plugin_failures() {
    let run = run_misbehaving(
        PluginLimits::default(),
        include_str!("fixtures/reports-that-break-the-plugin-protocol-are-plugin-failures.yml"),
    );
    similar_asserts::assert_eq!(
        actual: only_failure_cause(&run),
        expected: &PluginFailureCause::ProtocolViolation(PluginProtocolViolation::UndeclaredCode {
            code: "undeclared-code".to_owned()
        })
    );
    let text =
        include_str!("fixtures/reports-that-break-the-plugin-protocol-are-plugin-failures-2.yml");
    let length = u32::try_from(text.len()).unwrap();
    let run = run_misbehaving(PluginLimits::default(), text);
    similar_asserts::assert_eq!(
        actual: only_failure_cause(&run),
        expected: &PluginFailureCause::ProtocolViolation(PluginProtocolViolation::SpanOutsideDocument {
            start: 0,
            end: length + 1,
            document_length: length,
        })
    );
}

#[test]
fn components_that_are_not_plugins_fail_to_load_with_typed_errors() {
    let host = host_with(PluginLimits::default());
    let not_wasm = host.load(PluginComponent {
        display_name: "not-wasm.wasm",
        bytes: b"not wasm",
    });
    let Err(PluginLoadError::Compilation { component, .. }) = not_wasm else {
        panic!("{:?}", not_wasm.err());
    };
    similar_asserts::assert_eq!(actual: component, expected: "not-wasm.wasm");
    let empty_component = host.load(PluginComponent {
        display_name: "empty.wasm",
        bytes: b"\0asm\x0d\0\x01\0",
    });
    let Err(PluginLoadError::Instantiation { component, .. }) = empty_component else {
        panic!("{:?}", empty_component.err());
    };
    similar_asserts::assert_eq!(actual: component, expected: "empty.wasm");
    let starved = host_with(PluginLimits {
        memory_bytes: 1,
        ..PluginLimits::default()
    });
    similar_asserts::assert_eq!(
        actual: load(&starved, host_protocol_probe_plugin_component()).err(),
        expected: Some(PluginLoadError::Description {
            component: host_protocol_probe_plugin_component().file_name().to_owned(),
            failure: PluginCallFailure::MemoryLimitExceeded { limit_bytes: 1 },
        })
    );
}

fn with_plugin_interface_version_renamed(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert!(
        from.len() == to.len(),
        "plugin interface version {from:?} and {to:?} differ in length"
    );
    let mut renamed = bytes.to_vec();
    for interface in ["rules", "types"] {
        let old_name = format!("actionlint:plugin/{interface}@{from}");
        let new_name = format!("actionlint:plugin/{interface}@{to}");
        let mut start = 0;
        while let Some(offset) = renamed[start..]
            .windows(old_name.len())
            .position(|window| window == old_name.as_bytes())
        {
            let position = start + offset;
            renamed[position..position + old_name.len()].copy_from_slice(new_name.as_bytes());
            start = position + old_name.len();
        }
    }
    assert_ne!(renamed, bytes);
    renamed
}

#[test]
fn a_plugin_built_for_an_interface_version_this_host_lacks_fails_to_load_with_the_versions_and_the_remedy()
 {
    let host = host_with(PluginLimits::default());
    let bytes = with_plugin_interface_version_renamed(
        &step_name_required_plugin_component().bytes(),
        "0.0.0",
        "0.9.0",
    );
    let error = host
        .load(PluginComponent {
            display_name: "plugins/step-name-required-0.9.0.wasm",
            bytes: &bytes,
        })
        .err()
        .unwrap();
    similar_asserts::assert_eq!(
        actual: error,
        expected: PluginLoadError::UnsupportedInterfaceVersion {
            component: "plugins/step-name-required-0.9.0.wasm".to_owned(),
            built_for_versions: vec!["0.9.0".to_owned()],
            host_interface: &HostPluginInterface {
                package_name: "actionlint:plugin",
                working_version: "0.0.0",
                supported_versions: &["0.0.0"],
                plugin_sdk_version: env!("CARGO_PKG_VERSION"),
            },
        }
    );
}

#[test]
fn a_script_reaches_every_rule_that_reads_its_language_and_other_scripts_are_noted() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, host_protocol_probe_plugin_component()).unwrap();
    let script_rules: Vec<(&str, &[String])> = plugin
        .rules()
        .iter()
        .filter(|rule| !rule.declaration.script_languages().is_empty())
        .map(|rule| {
            (
                rule.declaration.id().as_str(),
                rule.declaration.script_languages(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: script_rules,
        expected: [
            (
                "misbehaving:report-shell-scripts",
                &["bash".to_owned(), "sh".to_owned()][..]
            ),
            ("misbehaving:report-python-scripts", &["python".to_owned()][..]),
        ]
    );
    let project = workflow_project(include_str!(
        "fixtures/a-script-reaches-every-rule-that-reads-its-language-and-other-scripts-are-noted.yml"
    ));
    let shells = CustomShells::new(vec![CustomShell::new(
        "nix develop -c bash {0}",
        ScriptLanguage::new("bash").unwrap(),
    )]);
    let run = run_plugin(&host, &plugin, &project, &shells);
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let source = project.documents()[0].source();
    let reported_scripts: Vec<(&str, &str)> = run
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code().as_str() == "script")
        .map(|diagnostic| (diagnostic.rule().as_str(), diagnostic.message()))
        .collect();
    similar_asserts::assert_eq!(
        actual: reported_scripts,
        expected: [
            ("misbehaving:report-shell-scripts", "bash script under bash"),
            ("misbehaving:report-shell-scripts", "sh script under sh"),
            (
                "misbehaving:report-shell-scripts",
                "bash script under nix develop -c bash {0}"
            ),
            ("misbehaving:report-python-scripts", "python script under python"),
        ]
    );
    let unchecked: Vec<(String, Option<&str>)> = run
        .unchecked_scripts
        .iter()
        .map(|script| {
            (
                script.reason.to_string(),
                source.slice(script.location.span),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: unchecked,
        expected: [
            (r#""pwsh": not checked (no plugin)"#.to_owned(), Some("pwsh")),
            (
                r#""perl {0}": not checked (unknown shell)"#.to_owned(),
                Some("perl {0}")
            ),
        ]
    );
}

#[test]
fn without_a_script_rule_no_script_is_noted() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, step_name_required_plugin_component()).unwrap();
    let run = run_plugin(
        &host,
        &plugin,
        &workflow_project(include_str!(
            "fixtures/without-a-script-rule-no-script-is-noted.yml"
        )),
        &CustomShells::default(),
    );
    similar_asserts::assert_eq!(actual: run, expected: ExternalRuleRun::default());
}
