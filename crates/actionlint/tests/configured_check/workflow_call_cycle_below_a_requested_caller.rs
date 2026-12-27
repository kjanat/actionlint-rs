use std::path::PathBuf;

use actionlint::CheckSettings;
use actionlint::check_paths;
use actionlint::memory::InMemoryFileSystem;
use actionlint_project_model::cancellation::AnalysisCancellation;
use indoc::indoc;

use super::environment;
use super::no_remote_files;

const CALLER: &str = "repo/.github/workflows/ci.yml";
const FIRST: &str = "repo/.github/workflows/first.yml";
const SECOND: &str = "repo/.github/workflows/second.yml";

fn repository_whose_caller_calls_two_workflows_that_call_each_other() -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            CALLER,
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/first.yml
            "#},
        )
        .with_file(
            FIRST,
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/second.yml
            "#},
        )
        .with_file(
            SECOND,
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/first.yml
            "#},
        )
}

fn workflow_call_findings_of_inputs(
    file_system: &InMemoryFileSystem,
    inputs: &[&str],
) -> Vec<(String, String)> {
    let paths: Vec<PathBuf> = inputs.iter().map(PathBuf::from).collect();
    let mut findings: Vec<(String, String)> = check_paths(
        &environment(
            file_system,
            &no_remote_files,
            Some(PathBuf::from("platform-cache")),
        ),
        &paths,
        &CheckSettings::default(),
        &AnalysisCancellation::never_cancelled(),
    )
    .unwrap()
    .iter()
    .flat_map(|checked| {
        checked
            .analysis
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.rule().as_str() == "workflow-call")
            .map(|diagnostic| {
                (
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .map(|source| source.name().to_owned())
                        .unwrap_or_default(),
                    diagnostic.code().to_string(),
                )
            })
    })
    .collect();
    findings.sort();
    findings
}

fn finding(file: &str, code: &str) -> (String, String) {
    (file.to_owned(), code.to_owned())
}

#[test]
fn a_check_of_the_caller_reports_the_loop_below_it_in_the_files_that_form_it() {
    let file_system = repository_whose_caller_calls_two_workflows_that_call_each_other();
    similar_asserts::assert_eq!(
        actual: [
            workflow_call_findings_of_inputs(&file_system, &[CALLER]),
            workflow_call_findings_of_inputs(&file_system, &["repo"]),
        ],
        expected: [
            vec![
                finding(FIRST, "reusable-workflow-call-cycle"),
                finding(SECOND, "reusable-workflow-call-cycle"),
            ],
            vec![
                finding(FIRST, "reusable-workflow-call-cycle"),
                finding(SECOND, "reusable-workflow-call-cycle"),
            ],
        ]
    );
}
