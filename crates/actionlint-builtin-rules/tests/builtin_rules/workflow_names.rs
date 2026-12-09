use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_project_model::{Project, WorkflowNameCoverage, WorkflowNameInventory};
use indoc::{formatdoc, indoc};

use crate::common::{ProjectFixture, findings, texts};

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

fn notes(project: &Project, rule: &str) -> Vec<String> {
    analyze(project, &builtin_rule_set().unwrap())
        .completeness
        .reasons_for_incompleteness()
        .iter()
        .filter(|reason| reason.starts_with(&format!("rule {rule} ")))
        .cloned()
        .collect()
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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[0].message,
        "workflow name \"Publish packages\" is also used by \".github/workflows/expression.yml\", \".github/workflows/publish-crates.yml\" (as \"publish packages\"), \".github/workflows/release-go.yml\", and the Actions tab and workflow_run filters cannot tell these workflows apart"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("give each workflow its own name")
    );
    assert_eq!(
        notes(&project, "duplicate-workflow-name"),
        [
            "rule duplicate-workflow-name cannot compare the workflow name \"Publish packages\" with the name of \".github/workflows/list.yml\", which the check could not parse in .github/workflows/checked.yml",
            "rule duplicate-workflow-name cannot compare the workflow name \"Publish packages\" with the name of \".github/workflows/list.yml\", which the check could not parse in .github/workflows/release-go.yml",
        ]
    );
}

#[test]
fn duplicate_workflow_name_notes_an_inventory_it_cannot_complete() {
    let inventory_notes = |inventory: Option<WorkflowNameInventory>| {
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
            texts(&findings(&project, "duplicate-workflow-name"))
                .into_iter()
                .map(|(document, code, text)| format!("{document} {code} {text}"))
                .collect::<Vec<_>>(),
            notes(&project, "duplicate-workflow-name"),
        )
    };
    assert_eq!(
        inventory_notes(Some(WorkflowNameInventory::NotRead)),
        (
            vec![],
            vec![
                "rule duplicate-workflow-name cannot check the workflow name \"CI\", and the check did not read the workflows directory in .github/workflows/ci.yml".to_owned()
            ]
        )
    );
    assert_eq!(
        inventory_notes(Some(WorkflowNameInventory::DirectoryUnreadable {
            detail: "permission denied".to_owned()
        })),
        (
            vec![],
            vec![
                "rule duplicate-workflow-name cannot check the workflow name \"CI\", and the workflows directory could not be read: permission denied in .github/workflows/ci.yml".to_owned()
            ]
        )
    );
    assert_eq!(
        inventory_notes(None),
        (
            vec![".github/workflows/ci.yml workflow-name-used-twice CI".to_owned()],
            vec![
                "rule duplicate-workflow-name can compare the workflow name \"CI\" with the supplied workflow files only in .github/workflows/ci.yml".to_owned()
            ]
        )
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
    assert_eq!(
        texts(&findings),
        [(
            ".github/workflows/consumer.yml",
            "workflow-pattern-matches-no-workflow",
            "Deploy"
        )]
    );
    assert_eq!(
        findings[0].message,
        "the workflow_run pattern \"Deploy\" matches no workflow name, and GitHub never starts this workflow for it"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some(
            "use the name of an existing workflow or a pattern that matches one, and leave out its file name"
        )
    );
    assert_eq!(notes(&project, "workflow-run-names"), Vec::<String>::new());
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
    assert_eq!(
        texts(&excluded),
        [(
            ".github/workflows/consumer.yml",
            "workflow-patterns-exclude-every-workflow",
            "'B*'"
        )]
    );
    assert_eq!(
        excluded[0].message,
        "the workflow_run patterns exclude every workflow they include, and GitHub never starts this workflow from them"
    );
    assert_eq!(
        excluded[0].help.as_deref(),
        Some("remove the exclusion, or include a workflow that it leaves")
    );
    assert_eq!(findings_for("['B*', '!Build', 'Build']"), []);
    assert_eq!(findings_for("['C*', '!Build']"), []);
}

#[test]
fn workflow_run_names_reads_a_literal_expression_name_and_notes_names_it_cannot_determine() {
    let notes_for = |names: &[(&str, &str)], coverage| {
        let mut fixture = ProjectFixture::new();
        let consumer = consumer("[Deploy]");
        checked_workflow(&mut fixture, ".github/workflows/consumer.yml", &consumer);
        let mut files = vec![(".github/workflows/consumer.yml", consumer.as_str())];
        files.extend_from_slice(names);
        fixture.workflow_names(&files, coverage);
        let project = fixture.build();
        assert_eq!(findings(&project, "workflow-run-names"), []);
        notes(&project, "workflow-run-names")
    };
    assert_eq!(
        notes_for(
            &[(
                ".github/workflows/expression.yml",
                &named("${{ 'Deploy' }}")
            )],
            WorkflowNameCoverage::EveryWorkflowFile
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        notes_for(
            &[(".github/workflows/list.yml", "- not a workflow\n")],
            WorkflowNameCoverage::EveryWorkflowFile
        ),
        [
            "rule workflow-run-names cannot check the workflow_run patterns, and the check could not parse \".github/workflows/list.yml\" in .github/workflows/consumer.yml"
        ]
    );
    assert_eq!(
        notes_for(&[], WorkflowNameCoverage::SuppliedFilesOnly),
        [
            "rule workflow-run-names cannot check the workflow_run patterns, and the names of workflow files outside the supplied files are unknown in .github/workflows/consumer.yml"
        ]
    );
}
