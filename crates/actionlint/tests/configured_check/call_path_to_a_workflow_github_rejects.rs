use std::path::PathBuf;

use actionlint::{CommandLineSettings, InMemoryFileSystem, check_paths_with_configuration};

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
    let checked = check_paths_with_configuration(
        &environment(
            &repository_of(files),
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &[PathBuf::from(format!("repo/.github/workflows/{entry}"))],
        &CommandLineSettings::default(),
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
