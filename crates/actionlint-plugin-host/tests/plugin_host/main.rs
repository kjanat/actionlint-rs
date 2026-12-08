use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use actionlint_diagnostic::Severity;
use actionlint_plugin_host::{
    COMPILED_COMPONENT_DIRECTORY, CompiledComponentSource, LoadedPlugin, PluginCallFailure,
    PluginComponent, PluginContractViolation, PluginFailureCause, PluginHost, PluginLimits,
    PluginLoadError, PluginRun, run_plugins,
};
use actionlint_project_model::{DocumentKind, DocumentRole, Project, ProjectBuilder};

const STEP_NAME_REQUIRED_COMPONENT: &str = "actionlint_example_step_name_required_plugin.wasm";
const MISBEHAVING_COMPONENT: &str = "actionlint_example_misbehaving_plugin.wasm";

fn component_bytes(file_name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("../wasm32-wasip2/release")
        .join(file_name);
    fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}; `mise run plugins:examples` builds the example plugin components",
            path.display()
        )
    })
}

fn fresh_directory(name: &str) -> PathBuf {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    match fs::remove_dir_all(&directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    directory
}

fn shared_cache_directory() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("plugin-host-shared-cache")
}

fn host_with(limits: PluginLimits) -> PluginHost {
    PluginHost::new(&shared_cache_directory(), limits).unwrap()
}

fn load(host: &PluginHost, file_name: &str) -> Result<LoadedPlugin, PluginLoadError> {
    host.load(PluginComponent {
        display_name: file_name,
        bytes: &component_bytes(file_name),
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

fn run_misbehaving(limits: PluginLimits, text: &str) -> PluginRun {
    let host = host_with(limits);
    let plugin = load(&host, MISBEHAVING_COMPONENT).unwrap();
    run_plugins(&host, &[plugin], &workflow_project(text))
}

fn only_failure_cause(run: &PluginRun) -> &PluginFailureCause {
    assert_eq!(run.diagnostics, []);
    let [failure] = run.failures.as_slice() else {
        panic!("{:?}", run.failures);
    };
    assert_eq!(failure.plugin.as_str(), "misbehaving");
    assert_eq!(failure.rule.as_str(), "misbehaving:misbehave");
    assert_eq!(failure.document, ".github/workflows/ci.yml");
    &failure.cause
}

const UNNAMED_STEP_WORKFLOW: &str = "on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - name: Named
        run: echo named
      - run: echo unnamed
";

#[test]
fn a_component_compiles_once_and_later_hosts_load_it_from_the_cache_directory() {
    let cache_directory = fresh_directory("plugin-host-cache-reuse");
    let first_host = PluginHost::new(&cache_directory, PluginLimits::default()).unwrap();
    let first = load(&first_host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(first.compiled(), CompiledComponentSource::CompiledNow);
    assert_eq!(
        first_host.cache().directory(),
        cache_directory.join(COMPILED_COMPONENT_DIRECTORY)
    );
    let cached: Vec<PathBuf> = fs::read_dir(first_host.cache().directory())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(cached.len(), 1);
    assert_eq!(
        cached[0]
            .extension()
            .and_then(|extension| extension.to_str()),
        Some("cwasm")
    );
    let second_host = PluginHost::new(&cache_directory, PluginLimits::default()).unwrap();
    let second = load(&second_host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(second.compiled(), CompiledComponentSource::LoadedFromCache);
    assert_eq!(second_host.limits(), PluginLimits::default());
    fs::write(&cached[0], b"not a compiled component").unwrap();
    let third = load(&second_host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(third.compiled(), CompiledComponentSource::CompiledNow);
    fs::remove_dir_all(&cache_directory).unwrap();
}

#[test]
fn an_unwritable_cache_directory_leaves_compilation_working() {
    let parent = fresh_directory("plugin-host-cache-unwritable");
    fs::create_dir_all(&parent).unwrap();
    let file_in_the_way = parent.join("regular-file");
    fs::write(&file_in_the_way, b"").unwrap();
    let host = PluginHost::new(&file_in_the_way, PluginLimits::default()).unwrap();
    for _ in 0..2 {
        let plugin = load(&host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
        assert_eq!(plugin.compiled(), CompiledComponentSource::CompiledNow);
    }
    let left_behind: Vec<PathBuf> = fs::read_dir(&parent)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(left_behind, [file_in_the_way]);
    fs::remove_dir_all(&parent).unwrap();
}

#[test]
fn the_example_plugin_reports_an_unnamed_step_with_a_namespaced_rule_id() {
    let host = host_with(PluginLimits::default());
    let plugin = load(&host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(plugin.name().as_str(), "example");
    let declarations = plugin.declarations();
    assert_eq!(declarations.len(), 1);
    assert_eq!(declarations[0].id().as_str(), "example:step-name-required");
    assert_eq!(declarations[0].subject(), "Step");
    assert_eq!(plugin.rules()[0].local_id, "step-name-required");
    let project = workflow_project(UNNAMED_STEP_WORKFLOW);
    let run = run_plugins(&host, &[plugin], &project);
    assert_eq!(run.failures, []);
    let [diagnostic] = run.diagnostics.as_slice() else {
        panic!("{:?}", run.diagnostics);
    };
    assert_eq!(diagnostic.rule().as_str(), "example:step-name-required");
    assert_eq!(diagnostic.code().as_str(), "missing-step-name");
    assert_eq!(diagnostic.severity(), Severity::Warning);
    assert_eq!(diagnostic.message(), "step has no name");
    let source = project.documents()[0].source();
    assert_eq!(
        source.slice(diagnostic.origin().span),
        Some("run: echo unnamed")
    );
}

#[test]
fn no_plugins_and_documents_from_other_repositories_cost_no_plugin_call() {
    let host = host_with(PluginLimits::default());
    assert_eq!(
        run_plugins(&host, &[], &workflow_project("on: push\n")),
        PluginRun::default()
    );
    let plugin = load(&host, MISBEHAVING_COMPONENT).unwrap();
    let mut builder = ProjectBuilder::new();
    builder
        .add_remote_document(
            "owner/repository/.github/workflows/reusable.yml",
            "# plugin-trap\non: workflow_call\n",
            DocumentKind::Workflow,
            DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
        )
        .unwrap();
    assert_eq!(
        run_plugins(&host, &[plugin], &builder.build()),
        PluginRun::default()
    );
}

#[test]
fn a_plugin_report_on_a_document_becomes_a_diagnostic_with_its_declared_severity() {
    let run = run_misbehaving(PluginLimits::default(), "on: push\n");
    assert_eq!(run.failures, []);
    let [diagnostic] = run.diagnostics.as_slice() else {
        panic!("{:?}", run.diagnostics);
    };
    assert_eq!(diagnostic.rule().as_str(), "misbehaving:misbehave");
    assert_eq!(diagnostic.code().as_str(), "declared-code");
    assert_eq!(diagnostic.severity(), Severity::Error);
}

#[test]
fn a_trap_is_a_plugin_failure() {
    let run = run_misbehaving(PluginLimits::default(), "# plugin-trap\non: push\n");
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::Call(PluginCallFailure::Trapped {
            trap: "wasm trap: wasm `unreachable` instruction executed".to_owned()
        })
    );
}

#[test]
fn a_call_past_its_deadline_is_interrupted() {
    let limits = PluginLimits {
        call_deadline: Duration::from_millis(200),
        ..PluginLimits::default()
    };
    let run = run_misbehaving(limits, "# plugin-endless-loop\non: push\n");
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::Call(PluginCallFailure::DeadlineExceeded {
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
    let run = run_misbehaving(limits, "# plugin-memory-exhaustion\non: push\n");
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::Call(PluginCallFailure::MemoryLimitExceeded {
            limit_bytes: 32 << 20
        })
    );
}

#[test]
fn an_error_returned_by_the_plugin_is_a_plugin_failure() {
    let run = run_misbehaving(PluginLimits::default(), "# plugin-error\non: push\n");
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::Call(PluginCallFailure::ReturnedError {
            message: "the plugin refuses this document".to_owned()
        })
    );
}

#[test]
fn reports_that_break_the_contract_are_plugin_failures() {
    let run = run_misbehaving(
        PluginLimits::default(),
        "# plugin-undeclared-code\non: push\n",
    );
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::ContractViolation(PluginContractViolation::UndeclaredCode {
            code: "undeclared-code".to_owned()
        })
    );
    let text = "# plugin-span-outside-document\non: push\n";
    let length = u32::try_from(text.len()).unwrap();
    let run = run_misbehaving(PluginLimits::default(), text);
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::ContractViolation(PluginContractViolation::SpanOutsideDocument {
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
    assert!(matches!(
        not_wasm,
        Err(PluginLoadError::Compilation { component, .. }) if component == "not-wasm.wasm"
    ));
    let empty_component = host.load(PluginComponent {
        display_name: "empty.wasm",
        bytes: b"\0asm\x0d\0\x01\0",
    });
    assert!(matches!(
        empty_component,
        Err(PluginLoadError::Instantiation { component, .. }) if component == "empty.wasm"
    ));
    let starved = host_with(PluginLimits {
        memory_bytes: 1,
        ..PluginLimits::default()
    });
    assert!(matches!(
        load(&starved, MISBEHAVING_COMPONENT),
        Err(PluginLoadError::Description {
            failure: PluginCallFailure::MemoryLimitExceeded { limit_bytes: 1 },
            ..
        })
    ));
}
