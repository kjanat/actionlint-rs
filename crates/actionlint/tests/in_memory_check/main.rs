use indoc::indoc;
use std::path::{Path, PathBuf};

use actionlint::{
    CheckError, InMemoryCheckError, InMemoryFile, InMemoryFilePathProblem,
    InMemoryRemoteRepositoryFiles, PluginReference, RemoteFileCachePolicy, RemoteRepositoryFiles,
    check_in_memory_files,
};
use actionlint_host_interfaces::{
    RemoteFileLocation, RemoteRepository, RemoteRepositoryHost, RemoteRevision,
};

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

fn findings(
    files: &[InMemoryFile],
    configuration: Option<&InMemoryFile>,
) -> Vec<(String, Option<String>)> {
    let checked = check_in_memory_files(files, configuration, &remote_with_checkout).unwrap();
    assert_eq!(checked.len(), 1);
    checked[0]
        .analysis
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let source = checked[0]
                .project
                .source(diagnostic.origin().source)
                .unwrap();
            (
                format!(
                    "{} {}/{}: {}",
                    source.name(),
                    diagnostic.rule(),
                    diagnostic.code(),
                    diagnostic.message()
                ),
                diagnostic.help().map(str::to_owned),
            )
        })
        .collect()
}

#[test]
fn files_resolve_local_actions_among_themselves_and_remote_actions_through_the_given_remote() {
    let files = [
        file(".github/workflows/ci.yml", WORKFLOW),
        file("actions/setup/action.yml", ACTION),
    ];
    assert_eq!(
        findings(&files, None),
        [
            (
                ".github/workflows/ci.yml unknown-input/input-not-declared-by-action: input \"fetch-depht\" is not declared by action \"actions/checkout@v4\"".to_owned(),
                Some("it accepts \"fetch-depth\"".to_owned())
            ),
            (
                ".github/workflows/ci.yml unknown-input/input-not-declared-by-action: input \"version\" is not declared by action \"./actions/setup\"".to_owned(),
                Some("it accepts no inputs".to_owned())
            ),
        ]
    );
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    assert!(checked[0].analysis.completeness.is_complete());
    assert!(checked[0].unavailable_plugins.is_empty());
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
    assert_eq!(findings(&files, Some(&configuration)), []);
    let checked =
        check_in_memory_files(&files, Some(&configuration), &remote_with_checkout).unwrap();
    assert_eq!(
        checked[0].unavailable_plugins,
        [PluginReference::LocalComponentFile {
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
        assert_eq!(
            error,
            InMemoryCheckError::InvalidFilePath {
                path: path.to_owned(),
                problem
            }
        );
        assert_eq!(error.to_string(), statement);
        assert_eq!(error.help(), help);
    }
    let repeated = file("a.yml", "");
    let error = check_in_memory_files(
        std::slice::from_ref(&repeated),
        Some(&repeated),
        &remote_with_checkout,
    )
    .unwrap_err();
    assert_eq!(
        error,
        InMemoryCheckError::DuplicateFilePath("a.yml".to_owned())
    );
    assert_eq!(error.to_string(), "file path \"a.yml\" is given twice");
    assert_eq!(error.help(), None);
    assert_eq!(
        InMemoryCheckError::Check(CheckError::NoCacheDirectory).to_string(),
        CheckError::NoCacheDirectory.to_string()
    );
    assert_eq!(
        InMemoryCheckError::Check(CheckError::NoCacheDirectory).help(),
        Some("pass --cache-directory or set network.cache-directory")
    );
    assert_eq!(
        check_in_memory_files(&[], None, &remote_with_checkout),
        Ok(Vec::new())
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
    assert_eq!(findings(&files, None), []);
    let checked = check_in_memory_files(&files, None, &remote_with_checkout).unwrap();
    assert_eq!(
        checked[0]
            .analysis
            .completeness
            .reasons_for_incompleteness(),
        [
            "\"./actions/elsewhere\" names a file outside the supplied files, and its contract is unknown",
            "\"./.github/workflows/elsewhere.yml\" names a file outside the supplied files, and its contract is unknown",
        ]
    );
}
