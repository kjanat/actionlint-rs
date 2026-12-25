use std::path::PathBuf;

use actionlint::{CheckSettings, check_paths_with_configuration};
use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;
use indoc::indoc;

use super::{environment, no_remote_files};

fn repository_of(files: &[(&str, &str)]) -> InMemoryFileSystem {
    files.iter().fold(
        InMemoryFileSystem::new().with_file("repo/.git/HEAD", ""),
        |file_system, (name, text)| {
            file_system.with_file(&format!("repo/.github/workflows/{name}"), *text)
        },
    )
}

fn workflow_call_codes_of_the_entry(files: &[(&str, &str)]) -> Vec<String> {
    let (entry, _) = files[0];
    workflow_call_codes_of(&repository_of(files), entry)
}

fn workflow_call_codes_of(file_system: &InMemoryFileSystem, entry: &str) -> Vec<String> {
    let checked = check_paths_with_configuration(
        &environment(
            file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from(format!("repo/.github/workflows/{entry}"))],
        &CheckSettings::default(),
    )
    .unwrap();
    let mut codes: Vec<String> = checked
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.rule().as_str() == "workflow-call")
                .filter(|diagnostic| {
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .is_some_and(|source| source.name().ends_with(entry))
                })
                .map(|diagnostic| diagnostic.code().to_string())
        })
        .collect();
    codes.sort();
    codes
}

macro_rules! probe {
    ($file:literal) => {
        (
            $file,
            include_str!(concat!(
                "../../../actionlint-conformance-testing/probes/github/2026-12-16-call-chain-to-a-workflow-github-rejects/",
                $file
            )),
        )
    };
}

/// GitHub rejected the entry of run 49801519527, whose wrapper calls a workflow with `bogus: 1`,
/// and the caller of run 49801519262, whose callee has `on: {workflow_call: {}, pull_request:}`.
/// The entry of run 49801519941 called a valid callee through a wrapper and ran.
#[test]
fn a_check_of_the_entry_alone_reports_a_workflow_github_rejects_anywhere_on_its_call_path() {
    similar_asserts::assert_eq!(
        actual: [
            workflow_call_codes_of_the_entry(&[
                probe!("probe-entry-through-a-wrapper-to-an-unknown-root-key.yml"),
                probe!("probe-entry-through-a-wrapper-to-an-unknown-root-key-wrapper.yml"),
                probe!("probe-entry-through-a-wrapper-to-an-unknown-root-key-callee.yml"),
            ]),
            workflow_call_codes_of_the_entry(&[
                probe!("probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon.yml"),
                probe!("probe-call-of-a-workflow-with-a-flow-event-key-with-a-colon-callee.yml"),
            ]),
            workflow_call_codes_of_the_entry(&[
                probe!("probe-entry-through-a-wrapper-control.yml"),
                probe!("probe-entry-through-a-wrapper-control-wrapper.yml"),
                probe!("probe-entry-through-a-wrapper-control-callee.yml"),
            ]),
        ],
        expected: [
            vec!["called-workflow-fails-to-load".to_owned()],
            vec!["called-workflow-fails-to-load".to_owned()],
            Vec::new(),
        ]
    );
}

/// GitHub ran a strategy with an inserted `max-parallel`: run 48331006818 of
/// kjanat/action-ref-lab. A matrix whose `${{ insert }}` repeats an axis loads, and the run fails
/// at startup.
#[test]
fn a_check_of_the_caller_alone_loads_a_callee_with_an_inserted_strategy_key_or_a_repeated_axis() {
    let caller = (
        "caller.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/callee.yml
        "#},
    );
    let callee_with_matrix = |matrix: &'static str| ("callee.yml", matrix);
    similar_asserts::assert_eq!(
        actual: [
            workflow_call_codes_of_the_entry(&[
                caller,
                callee_with_matrix(indoc! {r#"
                    on: workflow_call
                    permissions: {}
                    jobs:
                      test:
                        runs-on: ubuntu-slim
                        strategy:
                          fail-fast: true
                          ${{ insert }}:
                            max-parallel: 2
                          matrix:
                            os: [literal]
                        steps:
                          - run: echo
                "#}),
            ]),
            workflow_call_codes_of_the_entry(&[
                caller,
                callee_with_matrix(indoc! {r#"
                    on: workflow_call
                    permissions: {}
                    jobs:
                      test:
                        runs-on: ubuntu-slim
                        strategy:
                          matrix:
                            os: [a]
                            ${{ insert }}:
                              os: [b]
                        steps:
                          - run: echo
                "#}),
            ]),
            workflow_call_codes_of_the_entry(&[
                caller,
                callee_with_matrix(indoc! {r#"
                    on: workflow_call
                    permissions: {}
                    jobs:
                      test:
                        runs-on: ubuntu-slim
                        strategy:
                          matrix:
                            ${{ insert }}:
                              os: [b]
                            os: [a]
                        steps:
                          - run: echo
                "#}),
            ]),
        ],
        expected: [Vec::<String>::new(), Vec::new(), Vec::new()]
    );
}

#[test]
fn a_check_of_the_entry_alone_reports_a_wrapper_that_calls_a_workflow_outside_the_workflows_directory()
 {
    let file_system = repository_of(&[
        (
            "entry.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/wrapper.yml
            "#},
        ),
        (
            "wrapper.yml",
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  call:
                    uses: ./outside.yml
            "#},
        ),
    ])
    .with_file(
        "repo/outside.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    similar_asserts::assert_eq!(
        actual: workflow_call_codes_of(&file_system, "entry.yml"),
        expected: ["called-workflow-fails-to-load"]
    );
}
