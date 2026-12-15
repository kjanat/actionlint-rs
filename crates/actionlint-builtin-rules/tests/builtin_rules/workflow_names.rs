use actionlint_project_model::{WorkflowNameCoverage, WorkflowNameInventory};
use indoc::{formatdoc, indoc};

use crate::common::{
    OwnedFindingTextsAndUnevaluatedPlaces, ProjectFixture, findings, owned_texts, texts,
    unevaluated_place_parts, unevaluated_places_naming_rule,
};

const BODY: &str = indoc! {r#"
    on: push
    jobs:
      test:
        runs-on: ubuntu-latest
        steps: [{run: echo ok}]
"#};

fn named(name: &str) -> String {
    formatdoc!(
        r#"
        name: {name}
        {BODY}"#
    )
}

fn consumer(patterns: &str) -> String {
    formatdoc!(
        r#"
        name: Consumer
        on:
          workflow_run:
            workflows: {patterns}
            types: [completed]
        jobs:
          test:
            runs-on: ubuntu-latest
            steps: [{{run: echo ok}}]
        "#
    )
}

fn checked_workflow(fixture: &mut ProjectFixture, path: &str, text: &str) {
    let document = fixture.workflow(path, text);
    fixture.document_repository_path(document, path);
}

#[test]
fn duplicate_workflow_name_compares_checked_workflows_with_every_workflow_file() {
    let mut fixture = ProjectFixture::new();
    let checked = named("Publish packages");
    let release = named("Publish packages");
    checked_workflow(&mut fixture, ".github/workflows/checked.yml", &checked);
    checked_workflow(&mut fixture, ".github/workflows/release-go.yml", &release);
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: Bench
            description: d
            runs:
              using: composite
              steps: []
        "#},
    );
    fixture.workflow_names(
        &[
            (".github/workflows/bench.yml", &named("Bench")),
            (".github/workflows/checked.yml", &checked),
            (
                ".github/workflows/expression.yml",
                &named("${{ 'Publish packages' }}"),
            ),
            (".github/workflows/list.yml", "- not a workflow\n"),
            (
                ".github/workflows/publish-crates.yml",
                &named("publish packages"),
            ),
            (".github/workflows/release-go.yml", &release),
            (".github/workflows/unnamed.yml", BODY),
        ],
        WorkflowNameCoverage::EveryWorkflowFile,
    );
    let project = fixture.build();
    let findings = findings(&project, "duplicate-workflow-name");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: vec![
            (
                ".github/workflows/checked.yml",
                "workflow-name-used-twice",
                "Publish packages"
            ),
            (
                ".github/workflows/release-go.yml",
                "workflow-name-used-twice",
                "Publish packages"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings
            .first()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref())),
        expected: Some((
            "workflow name \"Publish packages\" is also used by \".github/workflows/expression.yml\", \".github/workflows/publish-crates.yml\" (as \"publish packages\"), \".github/workflows/release-go.yml\", and the Actions tab and workflow_run filters cannot tell these workflows apart",
            Some("give each workflow its own name"),
        ))
    );
    let unparsed_list = |document: &str| {
        unevaluated_place_parts(
            "cannot compare the workflow name \"Publish packages\" with the name of \
             \".github/workflows/list.yml\", which the check could not parse",
            document,
            &["Publish packages"],
        )
    };
    similar_asserts::assert_eq!(
        actual: unevaluated_places_naming_rule(&project, "duplicate-workflow-name"),
        expected: vec![
            unparsed_list(".github/workflows/checked.yml"),
            unparsed_list(".github/workflows/release-go.yml"),
        ]
    );
}

#[test]
fn duplicate_workflow_name_notes_an_inventory_it_cannot_complete() {
    let findings_and_notes = |inventory: Option<WorkflowNameInventory>| {
        let mut fixture = ProjectFixture::new();
        let text = named("CI");
        checked_workflow(&mut fixture, ".github/workflows/ci.yml", &text);
        match inventory {
            Some(inventory) => fixture.workflow_name_inventory(inventory),
            None => fixture.workflow_names(
                &[
                    (".github/workflows/ci.yml", &text),
                    (".github/workflows/nightly.yml", &named("ci")),
                ],
                WorkflowNameCoverage::SuppliedFilesOnly,
            ),
        }
        let project = fixture.build();
        (
            owned_texts(&findings(&project, "duplicate-workflow-name")),
            unevaluated_places_naming_rule(&project, "duplicate-workflow-name"),
        )
    };
    let note = |explanation: &str| {
        vec![unevaluated_place_parts(
            explanation,
            ".github/workflows/ci.yml",
            &["CI"],
        )]
    };
    let actual: Vec<(&str, OwnedFindingTextsAndUnevaluatedPlaces)> = vec![
        (
            "not read",
            findings_and_notes(Some(WorkflowNameInventory::NotRead)),
        ),
        (
            "directory unreadable",
            findings_and_notes(Some(WorkflowNameInventory::DirectoryUnreadable {
                detail: "permission denied".to_owned(),
            })),
        ),
        ("supplied files only", findings_and_notes(None)),
    ];
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "not read",
                (
                    Vec::new(),
                    note(
                        "cannot check the workflow name \"CI\", and the check did not read the workflows directory",
                    ),
                ),
            ),
            (
                "directory unreadable",
                (
                    Vec::new(),
                    note(
                        "cannot check the workflow name \"CI\", and the workflows directory could not be read: permission denied",
                    ),
                ),
            ),
            (
                "supplied files only",
                (
                    vec![(
                        ".github/workflows/ci.yml".to_owned(),
                        "workflow-name-used-twice".to_owned(),
                        "CI".to_owned(),
                    )],
                    note(
                        "can compare the workflow name \"CI\" with the supplied workflow files only",
                    ),
                ),
            ),
        ]
    );
}

#[test]
fn workflow_run_names_reports_a_pattern_that_matches_no_workflow_name() {
    let mut fixture = ProjectFixture::new();
    let consumer = consumer("[Deploy, 'B*', '!Nothing', .github/workflows/unnamed.yml]");
    checked_workflow(&mut fixture, ".github/workflows/consumer.yml", &consumer);
    fixture.workflow_names(
        &[
            (".github/workflows/build.yml", &named("Build")),
            (".github/workflows/consumer.yml", &consumer),
            (".github/workflows/unnamed.yml", BODY),
        ],
        WorkflowNameCoverage::EveryWorkflowFile,
    );
    let project = fixture.build();
    let findings = findings(&project, "workflow-run-names");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            ".github/workflows/consumer.yml",
            "workflow-pattern-matches-no-workflow",
            "Deploy"
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "the workflow_run pattern \"Deploy\" matches no workflow name, and GitHub never starts this workflow for it"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some(
            "use the name of an existing workflow or a pattern that matches one, and leave out its file name"
        )
    );
    similar_asserts::assert_eq!(
        actual: unevaluated_places_naming_rule(&project, "workflow-run-names"),
        expected: []
    );
}

#[test]
fn workflow_run_names_reports_patterns_that_exclude_every_workflow_they_include() {
    let findings_for = |patterns: &str| {
        let mut fixture = ProjectFixture::new();
        let consumer = consumer(patterns);
        checked_workflow(&mut fixture, ".github/workflows/consumer.yml", &consumer);
        fixture.workflow_names(
            &[
                (".github/workflows/build.yml", &named("Build")),
                (".github/workflows/consumer.yml", &consumer),
            ],
            WorkflowNameCoverage::EveryWorkflowFile,
        );
        findings(&fixture.build(), "workflow-run-names")
    };
    let excluded = findings_for("['B*', '!Build']");
    similar_asserts::assert_eq!(
        actual: texts(&excluded),
        expected: [(
            ".github/workflows/consumer.yml",
            "workflow-patterns-exclude-every-workflow",
            "'B*'"
        )]
    );
    similar_asserts::assert_eq!(
        actual: excluded[0].message,
        expected: "the workflow_run patterns exclude every workflow they include, and GitHub never starts this workflow from them"
    );
    similar_asserts::assert_eq!(
        actual: excluded[0].help.as_deref(),
        expected: Some("remove the exclusion, or include a workflow that it leaves")
    );
    similar_asserts::assert_eq!(actual: findings_for("['B*', '!Build', 'Build']"), expected: []);
    similar_asserts::assert_eq!(actual: findings_for("['C*', '!Build']"), expected: []);
}

#[test]
fn workflow_run_names_notes_names_it_cannot_determine() {
    let notes_for = |names: &[(&str, &str)], coverage| {
        let mut fixture = ProjectFixture::new();
        let consumer = consumer("[Deploy]");
        checked_workflow(&mut fixture, ".github/workflows/consumer.yml", &consumer);
        let mut files = vec![(".github/workflows/consumer.yml", consumer.as_str())];
        files.extend_from_slice(names);
        fixture.workflow_names(&files, coverage);
        let project = fixture.build();
        (
            owned_texts(&findings(&project, "workflow-run-names")),
            unevaluated_places_naming_rule(&project, "workflow-run-names"),
        )
    };
    let note = |explanation: &str| {
        vec![unevaluated_place_parts(
            explanation,
            ".github/workflows/consumer.yml",
            &["Deploy"],
        )]
    };
    similar_asserts::assert_eq!(
        actual: vec![
            (
                "an unparsed workflow file",
                notes_for(
                    &[(".github/workflows/list.yml", "- not a workflow\n")],
                    WorkflowNameCoverage::EveryWorkflowFile,
                ),
            ),
            (
                "supplied files only",
                notes_for(&[], WorkflowNameCoverage::SuppliedFilesOnly),
            ),
        ],
        expected: vec![
            (
                "an unparsed workflow file",
                (
                    Vec::new(),
                    note(
                        "cannot check the workflow_run patterns, and the check could not parse \
                         \".github/workflows/list.yml\"",
                    ),
                ),
            ),
            (
                "supplied files only",
                (
                    Vec::new(),
                    note(
                        "cannot check the workflow_run patterns, and the names of workflow files \
                         outside the supplied files are unknown",
                    ),
                ),
            ),
        ]
    );
}
