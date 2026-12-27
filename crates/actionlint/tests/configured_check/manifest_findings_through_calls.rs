use std::path::PathBuf;

use actionlint::CheckSettings;
use actionlint::check_paths;
use actionlint::memory::InMemoryFileSystem;
use actionlint_project_model::cancellation::AnalysisCancellation;
use indoc::indoc;

use super::environment;
use super::no_remote_files;

const WORKFLOW: &str = "repo/.github/workflows/ci.yml";
const MANIFEST: &str = "repo/action/action.yml";

fn repository_calling_a_local_action(workflow: &str, configuration: &str) -> InMemoryFileSystem {
    InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(WORKFLOW, workflow)
        .with_file(
            MANIFEST,
            include_str!("fixtures/local-action-with-an-unknown-runs-key.yml"),
        )
        .with_file("repo/.github/actionlint.yaml", configuration)
}

fn findings_of_inputs(file_system: &InMemoryFileSystem, inputs: &[&str]) -> Vec<(String, String)> {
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
            .filter(|diagnostic| {
                ["syntax-check", "unused-suppression"].contains(&diagnostic.rule().as_str())
            })
            .map(|diagnostic| {
                (
                    checked
                        .project
                        .source(diagnostic.origin().source)
                        .map(|source| source.name().to_owned())
                        .unwrap_or_default(),
                    format!("{}/{}", diagnostic.rule(), diagnostic.code()),
                )
            })
    })
    .collect();
    findings.sort();
    findings
}

fn finding(file: &str, rule_and_code: &str) -> (String, String) {
    (file.to_owned(), rule_and_code.to_owned())
}

#[test]
fn an_inline_directive_on_the_call_suppresses_a_finding_of_a_manifest_that_is_no_input() {
    let file_system = repository_calling_a_local_action(
        include_str!("fixtures/workflow-calling-a-local-action-under-an-ignore.yml"),
        "lint: {}\n",
    );
    similar_asserts::assert_eq!(
        actual: [
            findings_of_inputs(&file_system, &[WORKFLOW]),
            findings_of_inputs(&file_system, &[WORKFLOW, MANIFEST]),
            findings_of_inputs(&file_system, &[MANIFEST, WORKFLOW]),
        ],
        expected: [
            Vec::new(),
            vec![
                finding(WORKFLOW, "unused-suppression/unused-suppression-selector"),
                finding(MANIFEST, "syntax-check/unknown-key"),
            ],
            vec![
                finding(WORKFLOW, "unused-suppression/unused-suppression-selector"),
                finding(MANIFEST, "syntax-check/unknown-key"),
            ],
        ]
    );
}

#[test]
fn a_configured_ignore_of_the_calling_file_or_job_suppresses_a_finding_of_a_manifest_that_is_no_input()
 {
    let workflow = include_str!("fixtures/workflow-calling-a-local-action.yml");
    let ignoring_the_file = repository_calling_a_local_action(
        workflow,
        include_str!("fixtures/syntax-check-ignored-in-the-calling-workflow-configuration.yaml"),
    );
    let ignoring_the_job = repository_calling_a_local_action(
        workflow,
        include_str!("fixtures/syntax-check-ignored-in-the-calling-job-configuration.yaml"),
    );
    similar_asserts::assert_eq!(
        actual: [
            findings_of_inputs(&ignoring_the_file, &[WORKFLOW]),
            findings_of_inputs(&ignoring_the_job, &[WORKFLOW]),
            findings_of_inputs(&ignoring_the_file, &[WORKFLOW, MANIFEST]),
            findings_of_inputs(&ignoring_the_job, &[MANIFEST, WORKFLOW]),
        ],
        expected: [
            Vec::new(),
            Vec::new(),
            vec![finding(MANIFEST, "syntax-check/unknown-key")],
            vec![finding(MANIFEST, "syntax-check/unknown-key")],
        ]
    );
}

#[test]
fn an_inline_directive_on_the_reported_line_of_a_manifest_suppresses_its_finding_in_every_check() {
    let file_system = InMemoryFileSystem::new()
        .with_file("repo/.git/HEAD", "")
        .with_file(
            WORKFLOW,
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: $/action
            "#},
        )
        .with_file(
            MANIFEST,
            indoc! {r#"
                name: action
                description: test
                runs:
                  using: composite # actionlint:ignore syntax-check -- covered
            "#},
        );
    similar_asserts::assert_eq!(
        actual: [
            findings_of_inputs(&file_system, &[MANIFEST]),
            findings_of_inputs(&file_system, &[WORKFLOW]),
            findings_of_inputs(&file_system, &[WORKFLOW, MANIFEST]),
        ],
        expected: [Vec::new(), Vec::new(), Vec::new()]
    );
    let without_the_directive = file_system.with_file(
        MANIFEST,
        indoc! {r#"
            name: action
            description: test
            runs:
              using: composite
        "#},
    );
    similar_asserts::assert_eq!(
        actual: [
            findings_of_inputs(&without_the_directive, &[MANIFEST]),
            findings_of_inputs(&without_the_directive, &[WORKFLOW]),
        ],
        expected: [
            vec![finding(MANIFEST, "syntax-check/missing-required-key")],
            vec![finding(MANIFEST, "syntax-check/missing-required-key")],
        ]
    );
}
