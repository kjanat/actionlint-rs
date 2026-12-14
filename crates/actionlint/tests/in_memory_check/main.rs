use indoc::{formatdoc, indoc};
use std::path::{Path, PathBuf};

use actionlint::{
    CheckError, CheckedProject, InMemoryCheckError, InMemoryFile, InMemoryFilePathProblem,
    InMemoryRemoteRepositoryFiles, PluginReference, RemoteFileCachePolicy, RemoteRepositoryFiles,
    check_in_memory_files,
};
use actionlint_host_interfaces::{
    RemoteFileLocation, RemoteRepository, RemoteRepositoryHost, RemoteRevision,
};
use actionlint_project_model::DocumentOrigin;

#[path = "../shared_support/located_text.rs"]
mod located_text;

use located_text::rules_and_located_texts_of_each_incompleteness_note;

const WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
            with:
              fetch-depht: 1
          - uses: ./actions/setup
            with:
              version: 1
"#};

const ACTION: &str = indoc! {r#"
    name: Setup
    description: Set up
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

const CHECKOUT: &str = indoc! {r#"
    name: Checkout
    description: Check out a repository
    inputs:
      fetch-depth:
        description: Number of commits
    runs:
      using: node24
      main: dist/index.js
"#};

fn file(path: &str, text: &str) -> InMemoryFile {
    InMemoryFile {
        path: path.to_owned(),
        text: text.to_owned(),
    }
}

fn remote_with_checkout(
    _policy: RemoteFileCachePolicy,
    _directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    let checkout = RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: "actions".to_owned(),
                name: "checkout".to_owned(),
            },
            git_ref: "v4".to_owned(),
        },
        path: "action.yml".to_owned(),
    };
    Box::new(InMemoryRemoteRepositoryFiles::new().with_file(&checkout, CHECKOUT))
}

type Finding = (String, String, String);

fn findings(files: &[InMemoryFile], configuration: Option<&InMemoryFile>) -> Vec<Finding> {
    let checked = check_in_memory_files(files, configuration, &remote_with_checkout).unwrap();
    checked
        .iter()
        .flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                (
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .unwrap()
                        .name()
                        .to_owned(),
                    diagnostic.rule().to_string(),
                    diagnostic.code().to_string(),
                )
            })
        })
        .collect()
}

fn finding(file: &str, rule: &str, code: &str) -> Finding {
    (file.to_owned(), rule.to_owned(), code.to_owned())
}

#[test]
fn files_resolve_local_actions_among_themselves_and_remote_actions_through_the_given_remote() {
    let files = [
        file(".github/workflows/ci.yml", WORKFLOW),
        file("actions/setup/action.yml", ACTION),
    ];
    similar_asserts::assert_eq!(
        actual: findings(&files, None),
        expected: [
            finding(
                ".github/workflows/ci.yml",
                "unknown-input",
                "input-not-declared-by-action"
            ),
            finding(
                ".github/workflows/ci.yml",
                "unknown-input",
                "input-not-declared-by-action"
            ),
        ],
    );
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [],
    );
    similar_asserts::assert_eq!(actual: &checked[0].unavailable_plugins, expected: &[]);
}

#[test]
fn the_configuration_applies_and_a_configured_plugin_is_reported_unavailable() {
    let files = [
        file(".github/workflows/ci.yml", WORKFLOW),
        file("actions/setup/action.yml", ACTION),
    ];
    let configuration = file(
        "config/actionlint.yaml",
        indoc! {r#"
            lint:
              rules:
                disable: [unknown-input]
            plugins:
              - name: example
                component: plugins/example.wasm
        "#},
    );
    similar_asserts::assert_eq!(actual: findings(&files, Some(&configuration)), expected: []);
    let checked =
        check_in_memory_files(&files, Some(&configuration), &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: checked[0].unavailable_plugins,
        expected: [PluginReference::LocalComponentFile {
            path: PathBuf::from("./plugins/example.wasm")
        }]
    );
    let unknown_format = file("config/actionlint.ini", "");
    assert!(matches!(
        check_in_memory_files(&files, Some(&unknown_format), &remote_with_checkout),
        Err(InMemoryCheckError::Check(CheckError::Configuration(_)))
    ));
}

#[test]
fn paths_must_be_relative_repository_paths_given_once() {
    for (path, problem, statement, help) in [
        (
            "",
            InMemoryFilePathProblem::Empty,
            "file path \"\" is invalid: the path is empty",
            None,
        ),
        (
            "/a.yml",
            InMemoryFilePathProblem::StartsAtTheFileSystemRoot,
            "file path \"/a.yml\" is invalid: the path starts with \"/\"",
            Some("give a path relative to the repository root"),
        ),
        (
            "a\\b.yml",
            InMemoryFilePathProblem::HasABackslash,
            "file path \"a\\\\b.yml\" is invalid: the path holds \"\\\"",
            Some("separate segments with \"/\""),
        ),
        (
            "a//b.yml",
            InMemoryFilePathProblem::HasAnEmptySegment,
            "file path \"a//b.yml\" is invalid: the path holds an empty segment",
            None,
        ),
        (
            "a/../b.yml",
            InMemoryFilePathProblem::HasADotSegment,
            "file path \"a/../b.yml\" is invalid: the path holds a \".\" or \"..\" segment",
            None,
        ),
    ] {
        let error =
            check_in_memory_files(&[file(path, "")], None, &remote_with_checkout).unwrap_err();
        similar_asserts::assert_eq!(
            actual: error,
            expected: InMemoryCheckError::InvalidFilePath {
                path: path.to_owned(),
                problem
            }
        );
        similar_asserts::assert_eq!(actual: error.to_string(), expected: statement);
        similar_asserts::assert_eq!(actual: error.help(), expected: help);
    }
    let repeated = file("a.yml", "");
    let error = check_in_memory_files(
        std::slice::from_ref(&repeated),
        Some(&repeated),
        &remote_with_checkout,
    )
    .unwrap_err();
    similar_asserts::assert_eq!(
        actual: error,
        expected: InMemoryCheckError::DuplicateFilePath("a.yml".to_owned())
    );
    similar_asserts::assert_eq!(actual: error.to_string(), expected: "file path \"a.yml\" is given twice");
    similar_asserts::assert_eq!(actual: error.help(), expected: None);
    similar_asserts::assert_eq!(
        actual: InMemoryCheckError::Check(CheckError::NoCacheDirectory).to_string(),
        expected: CheckError::NoCacheDirectory.to_string()
    );
    similar_asserts::assert_eq!(
        actual: InMemoryCheckError::Check(CheckError::NoCacheDirectory).help(),
        expected: Some("pass --cache-directory or set network.cache-directory")
    );
    similar_asserts::assert_eq!(
        actual: check_in_memory_files(&[], None, &remote_with_checkout),
        expected: Ok(Vec::new())
    );
}

#[test]
fn local_references_outside_the_supplied_files_leave_the_analysis_incomplete() {
    let files = [file(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
                  - uses: ./actions/elsewhere
              call:
                uses: ./.github/workflows/elsewhere.yml
        "#},
    )];
    similar_asserts::assert_eq!(actual: findings(&files, None), expected: []);
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [
            (vec![], None, vec![("- uses: ", "./actions/elsewhere")]),
            (
                vec![],
                None,
                vec![("uses: ", "./.github/workflows/elsewhere.yml")]
            ),
        ],
    );
}

const POWERSHELL_STEP: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo $1
            shell: pwsh
"#};

fn checked_powershell_step(configuration: Option<&str>) -> CheckedProject {
    let files = [file(".github/workflows/ci.yml", POWERSHELL_STEP)];
    let configuration = configuration.map(|text| file(".github/actionlint.yaml", text));
    check_in_memory_files(&files, configuration.as_ref(), &remote_with_checkout)
        .unwrap()
        .remove(0)
}

const POWERSHELL_STEP_TEXT: &str = "run: echo $1\n        shell: pwsh";

const PWSH_EXPLANATION: &str =
    "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh";

#[test]
fn a_skipped_script_is_one_note_that_names_every_enabled_rule_that_skipped_it() {
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked_powershell_step(None)),
        expected: [(
            vec!["invalid-output-file"],
            Some((PWSH_EXPLANATION, ".github/workflows/ci.yml")),
            vec![("- ", POWERSHELL_STEP_TEXT)]
        )],
    );
    let with_two_more_script_rules = checked_powershell_step(Some(indoc! {r#"
        lint:
          rules:
            suspicious:
              workflow-command-syntax: warn
              errexit-status: warn
    "#}));
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&with_two_more_script_rules),
        expected: [(
            vec![
                "errexit-status",
                "invalid-output-file",
                "workflow-command-syntax"
            ],
            Some((PWSH_EXPLANATION, ".github/workflows/ci.yml")),
            vec![("- ", POWERSHELL_STEP_TEXT)]
        )],
    );
}

#[test]
fn a_disabled_rule_leaves_no_note() {
    let without_invalid_output_file = checked_powershell_step(Some(indoc! {r#"
        lint:
          rules:
            disable: [invalid-output-file]
            suspicious:
              workflow-command-syntax: warn
    "#}));
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&without_invalid_output_file),
        expected: [(
            vec!["workflow-command-syntax"],
            Some((PWSH_EXPLANATION, ".github/workflows/ci.yml")),
            vec![("- ", POWERSHELL_STEP_TEXT)]
        )],
    );
    for configuration in [
        indoc! {r#"
            lint:
              rules:
                disable: [invalid-output-file]
        "#},
        indoc! {r#"
            lint:
              rules:
                preset: none
        "#},
    ] {
        similar_asserts::assert_eq!(
            actual: rules_and_located_texts_of_each_incompleteness_note(&checked_powershell_step(
                Some(configuration)
            )),
            expected: [],
            "{configuration}"
        );
    }
}

#[test]
fn a_skipped_script_in_a_remote_action_leaves_no_note() {
    let remote_composite =
        |_policy: RemoteFileCachePolicy, _directory: &Path| -> Box<dyn RemoteRepositoryFiles> {
            let location = RemoteFileLocation {
                revision: RemoteRevision {
                    repository: RemoteRepository {
                        host: RemoteRepositoryHost::GitHubDotCom,
                        owner: "owner".to_owned(),
                        name: "tool".to_owned(),
                    },
                    git_ref: "v1".to_owned(),
                },
                path: "action.yml".to_owned(),
            };
            Box::new(InMemoryRemoteRepositoryFiles::new().with_file(
                &location,
                indoc! {r#"
                name: Tool
                description: Run a tool
                runs:
                  using: composite
                  steps:
                    - run: Write-Output $env:HOME
                      shell: pwsh
            "#},
            ))
        };
    let files = [file(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: owner/tool@v1
        "#},
    )];
    let checked = check_in_memory_files(&files, None, &remote_composite).unwrap();
    let remote_documents: Vec<&str> = checked[0]
        .project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::RemoteRepositoryFile)
        .map(|document| document.source().name())
        .collect();
    similar_asserts::assert_eq!(actual: remote_documents.len(), expected: 1, "{remote_documents:?}");
    similar_asserts::assert_eq!(
        actual: checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        expected: [] as [String; 0]
    );
}

#[test]
fn a_supplied_yaml_file_that_is_neither_workflow_nor_manifest_is_noted() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo build
    "#};
    let files = [
        file("ci.yml", workflow),
        file(".github/workflows/nested/build.yaml", workflow),
        file("scripts/build.sh", "echo build\n"),
        file(".github/workflows/ci.yml", workflow),
    ];
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        expected: [
            "file \"ci.yml\" is neither a workflow in .github/workflows nor an action manifest, and the check skipped it",
            "file \".github/workflows/nested/build.yaml\" is neither a workflow in .github/workflows nor an action manifest, and the check skipped it",
        ]
    );
}

#[test]
fn a_repository_url_in_uses_is_reported_and_leaves_no_note_for_its_reference() {
    let files = [file(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: https://github.com/actions/checkout@v4
        "#},
    )];
    similar_asserts::assert_eq!(
        actual: findings(&files, None),
        expected: [finding(
            ".github/workflows/ci.yml",
            "vendor-lock-in",
            "repository-url-in-uses"
        )],
    );
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [],
    );
}

#[test]
fn a_configuration_without_files_is_still_validated() {
    let configuration = file(
        "config/actionlint.yaml",
        indoc! {r#"
            mystery: 1
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings(&[], Some(&configuration)),
        expected: [finding(
            "config/actionlint.yaml",
            "configuration",
            "unknown-configuration-key"
        )],
    );
    similar_asserts::assert_eq!(
        actual: check_in_memory_files(&[], None, &remote_with_checkout),
        expected: Ok(Vec::new()),
    );
}

#[test]
fn an_execution_file_outside_the_supplied_files_is_noted_and_never_reported_missing() {
    let files = [file(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: node24
              main: dist/index.js
        "#},
    )];
    similar_asserts::assert_eq!(actual: findings(&files, None), expected: []);
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [(
            vec!["missing-file"],
            Some((
                "cannot check runs.main \"dist/index.js\", a file outside the supplied files",
                "action.yml"
            )),
            vec![("main: ", "dist/index.js")]
        )],
    );
}

#[test]
fn workflow_names_outside_the_supplied_files_are_noted() {
    let named = |name: &str| {
        formatdoc! {r#"
            name: {name}
            on: push
            permissions: {{}}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ok
        "#}
    };
    let files = [file(".github/workflows/ci.yml", &named("CI"))];
    similar_asserts::assert_eq!(actual: findings(&files, None), expected: []);
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    similar_asserts::assert_eq!(
        actual: rules_and_located_texts_of_each_incompleteness_note(&checked[0]),
        expected: [(
            vec!["duplicate-workflow-name"],
            Some((
                "can compare the workflow name \"CI\" with the supplied workflow files only",
                ".github/workflows/ci.yml"
            )),
            vec![("name: ", "CI")]
        )],
    );
    let files = [
        file(".github/workflows/ci.yml", &named("CI")),
        file(".github/workflows/nightly.yml", &named("ci")),
    ];
    similar_asserts::assert_eq!(
        actual: findings(&files, None),
        expected: [
            finding(
                ".github/workflows/ci.yml",
                "duplicate-workflow-name",
                "workflow-name-used-twice"
            ),
            finding(
                ".github/workflows/nightly.yml",
                "duplicate-workflow-name",
                "workflow-name-used-twice"
            ),
        ],
    );
}

#[test]
fn a_deprecated_input_of_a_local_action_resolved_among_the_files_is_reported() {
    let files = [
        file(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v4
                      - uses: ./actions/old
                        with:
                          token: x
            "#},
        ),
        file(
            "actions/old/action.yml",
            indoc! {r#"
                name: Old
                description: Old action
                inputs:
                  token:
                    description: Token
                    deprecationMessage: Use the GITHUB_TOKEN of the job
                runs:
                  using: composite
                  steps:
                    - run: echo old
                      shell: bash
            "#},
        ),
    ];
    similar_asserts::assert_eq!(
        actual: findings(&files, None),
        expected: [finding(
            ".github/workflows/ci.yml",
            "deprecated-input",
            "deprecated-input-supplied"
        )],
    );
}
