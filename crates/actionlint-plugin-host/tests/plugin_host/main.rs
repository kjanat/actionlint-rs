use indoc::indoc;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use actionlint_diagnostic::Severity;
use actionlint_plugin_host::{
    CompiledComponentStorage, LoadedPlugin, PluginCallFailure, PluginComponent,
    PluginContractViolation, PluginFailureCause, PluginHost, PluginLimits, PluginLoadError,
    PluginRun, run_plugins,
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
            "{}: {error}. `mise run plugins:examples` builds the example plugin components",
            path.display()
        )
    })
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

fn compiled_code_files(directory: &Path) -> Vec<(PathBuf, SystemTime)> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(compiled_code_files(&path));
        } else if path.extension().is_none() {
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            files.push((path, modified));
        }
    }
    files.sort();
    files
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

const UNNAMED_STEP_WORKFLOW: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - name: Named
            run: echo named
          - run: echo unnamed
"#};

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
    assert_eq!(
        diagnostic.help(),
        Some(r#"add a "name" key that says what the step does"#)
    );
    let source = project.documents()[0].source();
    assert_eq!(
        source.slice(diagnostic.origin().span),
        Some("run: echo unnamed")
    );
}

#[test]
fn a_host_compiles_each_distinct_component_once() {
    let host = host_with(PluginLimits::default());
    assert_eq!(host.compilation_count(), 0);
    let first = load(&host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    let second = load(&host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(host.compilation_count(), 1);
    let misbehaving = load(&host, MISBEHAVING_COMPONENT).unwrap();
    assert_eq!(host.compilation_count(), 2);
    assert_eq!(misbehaving.name().as_str(), "misbehaving");
    assert!(matches!(
        host.load(PluginComponent {
            display_name: "not-a-component.wasm",
            bytes: b"not a component",
        }),
        Err(PluginLoadError::Compilation { .. })
    ));
    assert_eq!(host.compilation_count(), 3);
    let run = run_plugins(&host, &[second], &workflow_project(UNNAMED_STEP_WORKFLOW));
    assert_eq!(run.failures, []);
    assert_eq!(run.diagnostics.len(), 1);
    assert_eq!(first.name().as_str(), "example");
}

#[test]
fn a_cache_directory_receives_compiled_code_and_a_later_host_reads_it_back() {
    let directory = fresh_directory("plugin-host-compiled-code-directory");
    let first_host = host_with_cache_directory(&directory);
    load(&first_host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    let written = compiled_code_files(&directory);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(written[0].0.starts_with(directory.join("modules")));
    let second_host = host_with_cache_directory(&directory);
    let plugin = load(&second_host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(second_host.compilation_count(), 1);
    assert_eq!(compiled_code_files(&directory), written);
    let run = run_plugins(
        &second_host,
        &[plugin],
        &workflow_project(UNNAMED_STEP_WORKFLOW),
    );
    assert_eq!(run.diagnostics.len(), 1);
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn an_unusable_cache_directory_leaves_compilation_working() {
    let parent = fresh_directory("plugin-host-unusable-compiled-code-directory");
    fs::create_dir_all(&parent).unwrap();
    let file_in_the_way = parent.join("regular-file");
    fs::write(&file_in_the_way, b"").unwrap();
    let host = host_with_cache_directory(&file_in_the_way);
    let plugin = load(&host, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert_eq!(plugin.name().as_str(), "example");
    assert_eq!(fs::read(&file_in_the_way).unwrap(), b"");
    let relative = host_with_cache_directory(Path::new("relative-compiled-code-directory"));
    load(&relative, STEP_NAME_REQUIRED_COMPONENT).unwrap();
    assert!(!Path::new("relative-compiled-code-directory").exists());
    fs::remove_dir_all(&parent).unwrap();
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
            indoc! {r#"
                # plugin-trap
                on: workflow_call
            "#},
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
    let run = run_misbehaving(
        PluginLimits::default(),
        indoc! {r#"
        # plugin-trap
        on: push
    "#},
    );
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
    let run = run_misbehaving(
        limits,
        indoc! {r#"
        # plugin-endless-loop
        on: push
    "#},
    );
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
    let run = run_misbehaving(
        limits,
        indoc! {r#"
        # plugin-memory-exhaustion
        on: push
    "#},
    );
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::Call(PluginCallFailure::MemoryLimitExceeded {
            limit_bytes: 32 << 20
        })
    );
}

#[test]
fn an_error_returned_by_the_plugin_is_a_plugin_failure() {
    let run = run_misbehaving(
        PluginLimits::default(),
        indoc! {r#"
        # plugin-error
        on: push
    "#},
    );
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
        indoc! {r#"
            # plugin-undeclared-code
            on: push
        "#},
    );
    assert_eq!(
        only_failure_cause(&run),
        &PluginFailureCause::ContractViolation(PluginContractViolation::UndeclaredCode {
            code: "undeclared-code".to_owned()
        })
    );
    let text = indoc! {r#"
        # plugin-span-outside-document
        on: push
    "#};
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

fn with_plugin_interface_version_renamed(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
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
        &component_bytes(STEP_NAME_REQUIRED_COMPONENT),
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
    assert_eq!(
        error,
        PluginLoadError::UnsupportedInterfaceVersion {
            component: "plugins/step-name-required-0.9.0.wasm".to_owned(),
            built_for_versions: vec!["0.9.0".to_owned()],
        }
    );
    assert_eq!(
        error.to_string(),
        format!(
            "plugin component plugins/step-name-required-0.9.0.wasm was built for the plugin \
             interface actionlint:plugin@0.9.0. This actionlint supports actionlint:plugin@0.0.0. \
             Rebuild the plugin with actionlint-plugin-sdk {}.",
            env!("CARGO_PKG_VERSION")
        )
    );
}
