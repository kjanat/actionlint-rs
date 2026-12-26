use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use indoc::indoc;

use crate::calendar_date_of_utc_fields;
use crate::lint_project_files;
use crate::lint_result::ColumnUnitName;
use crate::lint_result::IncompletenessNote;
use crate::lint_result::LintResult;
use crate::lint_result::ProjectFile;

fn file(path: &str, text: &str) -> ProjectFile {
    ProjectFile {
        path: path.to_owned(),
        text: text.to_owned(),
    }
}

const WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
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

const WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: [self-hosted, linux, arm]
        steps:
          - uses: actions/setup-node@v4
            with:
              node-version: 16
"#};

#[test]
fn a_date_of_the_host_lets_runner_support_and_runtime_lifecycle_report() {
    let rules_on = |assessment_date: Option<CalendarDate>| {
        let result = lint_project_files(
            &[file(
                ".github/workflows/ci.yml",
                WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE,
            )],
            Some(&file(
                ".github/actionlint.yaml",
                "repository: { service: github.com }\n",
            )),
            &[],
            assessment_date,
        )
        .unwrap();
        rules_of(&result)
            .into_iter()
            .filter(|rule| ["runner-support", "runtime-lifecycle"].contains(rule))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [rules_on(CalendarDate::parse("2026-12-08")), rules_on(None)],
        expected: [
            vec!["runner-support".to_owned(), "runtime-lifecycle".to_owned()],
            Vec::new(),
        ]
    );
}

#[test]
fn the_utc_fields_of_a_javascript_date_give_its_calendar_date_and_an_invalid_date_none() {
    similar_asserts::assert_eq!(
        actual: [
            calendar_date_of_utc_fields(2026, 11, 8),
            calendar_date_of_utc_fields(2024, 1, 29),
            calendar_date_of_utc_fields(0, 0, 0),
            calendar_date_of_utc_fields(2026, u32::MAX, 1),
        ],
        expected: [
            CalendarDate::parse("2026-12-08"),
            CalendarDate::parse("2024-02-29"),
            None,
            None,
        ]
    );
}

fn rules_of(result: &LintResult) -> Vec<&str> {
    result
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.rule.as_str())
        .collect()
}

fn places_of_the_analysis_incomplete_notes<'result>(
    result: &'result LintResult,
    text_of_the_file: &'result str,
) -> Vec<(Option<&'result str>, &'result str)> {
    result
        .incompleteness
        .iter()
        .filter_map(|note| match note {
            IncompletenessNote::AnalysisIncomplete { locations, .. } => Some(locations),
            IncompletenessNote::Unevaluated { .. }
            | IncompletenessNote::PluginNotAvailableHere { .. } => None,
        })
        .flatten()
        .map(|location| {
            (
                location.file.as_deref(),
                &text_of_the_file
                    [location.byte_span.start as usize..location.byte_span.end as usize],
            )
        })
        .collect()
}

#[test]
fn a_workflow_resolves_its_local_action_and_names_its_unresolved_remote_action() {
    let result = lint_project_files(
        &[
            file(".github/workflows/ci.yml", WORKFLOW),
            file("actions/setup/action.yml", ACTION),
        ],
        None,
        &[],
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: rules_of(&result), expected: ["unknown-input"]);
    similar_asserts::assert_eq!(
        actual: places_of_the_analysis_incomplete_notes(&result, WORKFLOW),
        expected: [(Some(".github/workflows/ci.yml"), "actions/checkout@v4")]
    );
    similar_asserts::assert_eq!(
        actual: result
            .incompleteness
            .iter()
            .filter(|note| !matches!(note, IncompletenessNote::AnalysisIncomplete { .. }))
            .cloned()
            .collect::<Vec<_>>(),
        expected: []
    );
    similar_asserts::assert_eq!(actual: result.complete, expected: false);
    similar_asserts::assert_eq!(
        actual: result.column_unit,
        expected: ColumnUnitName::Utf16CodeUnits
    );
    similar_asserts::assert_eq!(actual: result.rule_defects, expected: []);
}

const WORKFLOW_THAT_RUNS_A_REPOSITORY_SCRIPT: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - run: ./scripts/build.sh
"#};

const WORKFLOW_WITHOUT_A_REPOSITORY_SCRIPT: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - run: echo build
"#};

fn unevaluated_rules_with_the_text_under_their_locations<'result>(
    result: &'result LintResult,
    text_of_the_file: &'result str,
) -> Vec<(Vec<&'result str>, Vec<&'result str>)> {
    result
        .incompleteness
        .iter()
        .filter_map(|note| match note {
            IncompletenessNote::Unevaluated {
                rules, locations, ..
            } => Some((
                rules.iter().map(String::as_str).collect(),
                locations
                    .iter()
                    .map(|location| {
                        &text_of_the_file
                            [location.byte_span.start as usize..location.byte_span.end as usize]
                    })
                    .collect(),
            )),
            IncompletenessNote::AnalysisIncomplete { .. }
            | IncompletenessNote::PluginNotAvailableHere { .. } => None,
        })
        .collect()
}

#[test]
fn a_repository_script_run_by_a_step_gives_an_executable_bit_note_at_the_script() {
    let result = lint_project_files(
        &[
            file(
                ".github/workflows/ci.yml",
                WORKFLOW_THAT_RUNS_A_REPOSITORY_SCRIPT,
            ),
            file("scripts/build.sh", "echo build\n"),
        ],
        None,
        &[],
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: unevaluated_rules_with_the_text_under_their_locations(
            &result,
            WORKFLOW_THAT_RUNS_A_REPOSITORY_SCRIPT
        ),
        expected: [(vec!["executable-bit"], vec!["./scripts/build.sh"])]
    );
}

#[test]
fn a_workflow_without_a_repository_script_gives_no_executable_bit_note() {
    let result = lint_project_files(
        &[file(
            ".github/workflows/ci.yml",
            WORKFLOW_WITHOUT_A_REPOSITORY_SCRIPT,
        )],
        None,
        &[],
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: unevaluated_rules_with_the_text_under_their_locations(
            &result,
            WORKFLOW_WITHOUT_A_REPOSITORY_SCRIPT
        )
        .into_iter()
        .filter(|(rules, _)| rules.contains(&"executable-bit"))
        .collect::<Vec<_>>(),
        expected: []
    );
}

#[test]
fn a_configuration_applies_and_a_configured_plugin_is_a_note() {
    let result = lint_project_files(
        &[
            file(".github/workflows/ci.yml", WORKFLOW),
            file("actions/setup/action.yml", ACTION),
        ],
        Some(&file(
            ".github/actionlint.yml",
            indoc! {r#"
                lint:
                  rules:
                    disable: [unknown-input]
                plugins:
                  - name: example
                    component: example.wasm
            "#},
        )),
        &[],
        None,
    )
    .unwrap();
    similar_asserts::assert_eq!(actual: rules_of(&result), expected: Vec::<&str>::new());
    similar_asserts::assert_eq!(
        actual: result.incompleteness.last(),
        expected: Some(&IncompletenessNote::PluginNotAvailableHere {
            plugin: "./example.wasm".to_owned()
        })
    );
}

#[test]
fn invalid_paths_are_errors_with_the_message_and_help_of_the_in_memory_check() {
    let error = lint_project_files(&[file("/a.yml", "")], None, &[], None).unwrap_err();
    similar_asserts::assert_eq!(
        actual: error.to_string(),
        expected: "file path \"/a.yml\" is invalid: the path starts with \"/\""
    );
    similar_asserts::assert_eq!(
        actual: error.help(),
        expected: Some("give a path relative to the repository root")
    );
    similar_asserts::assert_eq!(actual: lint_project_files(&[], None, &[], None).unwrap().diagnostics, expected: []);
}
