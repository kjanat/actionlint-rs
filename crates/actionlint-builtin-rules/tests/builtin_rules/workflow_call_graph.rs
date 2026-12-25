use actionlint_project_model::{DocumentRole, Project, ProjectBuilder, UsesResolution, UsesSiteId};
use actionlint_workflow_documents::model::DocumentKind;
use indoc::{formatdoc, indoc};

use crate::common::{Finding, ProjectFixture, findings, findings_with_related_location_texts};
use crate::findings_reported_through_calls::{
    CallLocation, call_in_job, findings_reported_through_calls, places_and_calls,
};

const RULE: &str = "workflow-call";

const CALLED_WORKFLOW: &str = "./.github/workflows/called.yml";

const NUMBER_BOOLEAN_AND_STRING_INPUTS: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          qty:
            type: number
          flag:
            type: boolean
          label:
            type: string
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
"#};

fn findings_in_caller_of(called: &str, caller: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(".github/workflows/ci.yml", caller);
    let called = fixture.workflow(".github/workflows/called.yml", called);
    fixture.resolve_jobs_to_workflow(CALLED_WORKFLOW, called);
    findings(&fixture.build(), RULE)
}

fn codes_and_texts(findings: &[Finding]) -> Vec<(&str, &str)> {
    findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect()
}

#[test]
fn a_call_of_a_missing_local_workflow_is_reported_at_its_uses() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  call:
                    uses: ./.github/workflows/missing.yml
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let calls: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .map(|site| site.id)
        .collect();
    for call in calls {
        builder
            .resolve_uses(call, UsesResolution::LocalWorkflowFileMissing)
            .unwrap();
    }
    let findings = findings_reported_through_calls(&builder.build(), RULE);
    similar_asserts::assert_eq!(
        actual: places_and_calls(&findings),
        expected: [(
            ".github/workflows/ci.yml",
            "reusable-workflow-file-not-found",
            "./.github/workflows/missing.yml",
            vec![],
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].statement,
        expected: "reusable workflow \"./.github/workflows/missing.yml\" names a file absent from this repository, and GitHub fails the run that calls it"
    );
    similar_asserts::assert_eq!(actual: findings[0].help, expected: None);
}

fn project_with_a_caller_of_two_workflows_that_call_each_other() -> Project {
    let mut fixture = ProjectFixture::new();
    let first = fixture.workflow(
        ".github/workflows/first.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/second.yml
        "#},
    );
    let second = fixture.workflow(
        ".github/workflows/second.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/first.yml
        "#},
    );
    fixture.workflow(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/first.yml
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/first.yml", first);
    fixture.resolve_jobs_to_workflow("./.github/workflows/second.yml", second);
    fixture.build()
}

#[test]
fn two_workflows_that_call_each_other_form_a_cycle() {
    let findings = findings_reported_through_calls(
        &project_with_a_caller_of_two_workflows_that_call_each_other(),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: places_and_calls(&findings),
        expected: [
            (
                ".github/workflows/first.yml",
                "reusable-workflow-call-cycle",
                "./.github/workflows/second.yml",
                vec![],
            ),
            (
                ".github/workflows/second.yml",
                "reusable-workflow-call-cycle",
                "./.github/workflows/first.yml",
                vec![],
            ),
            (
                ".github/workflows/ci.yml",
                "called-workflow-fails-to-load",
                "./.github/workflows/first.yml",
                vec![],
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].statement,
        expected: "reusable workflow \"./.github/workflows/second.yml\" leads back to this workflow, and GitHub rejects a loop of workflow calls"
    );
    similar_asserts::assert_eq!(actual: findings[0].help, expected: None);
}

#[test]
fn a_call_of_a_workflow_in_a_loop_of_workflow_calls_fails_to_load_at_the_call() {
    let found = findings_with_related_location_texts(
        &project_with_a_caller_of_two_workflows_that_call_each_other(),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .filter(|finding| finding.finding.document == ".github/workflows/ci.yml")
            .map(|finding| {
                (
                    finding.finding.text.as_str(),
                    finding.finding.message.as_str(),
                    finding.finding.help.as_deref(),
                    finding.related_location_texts.clone(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [(
            "./.github/workflows/first.yml",
            "the called workflow calls a workflow that fails to load, and GitHub rejects this workflow",
            Some(
                "fix the call of \"./.github/workflows/second.yml\" in \"./.github/workflows/first.yml\""
            ),
            vec![(
                ".github/workflows/first.yml".to_owned(),
                "./.github/workflows/second.yml".to_owned()
            )],
        )]
    );
}

#[test]
fn a_call_reports_a_failure_behind_a_workflow_that_two_of_its_callees_call_and_that_loads() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/both.yml
        "#},
    );
    let both = fixture.workflow(
        ".github/workflows/both.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              first:
                uses: ./.github/workflows/first.yml
              second:
                uses: ./.github/workflows/second.yml
        "#},
    );
    let first = fixture.workflow(
        ".github/workflows/first.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              shared:
                uses: ./.github/workflows/shared.yml
        "#},
    );
    let second = fixture.workflow(
        ".github/workflows/second.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              shared:
                uses: ./.github/workflows/shared.yml
              missing:
                uses: ./.github/workflows/missing.yml
        "#},
    );
    let shared = fixture.workflow(
        ".github/workflows/shared.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo build
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/both.yml", both);
    fixture.resolve_jobs_to_workflow("./.github/workflows/first.yml", first);
    fixture.resolve_jobs_to_workflow("./.github/workflows/second.yml", second);
    fixture.resolve_jobs_to_workflow("./.github/workflows/shared.yml", shared);
    fixture.resolve_jobs_to_missing_workflow_file("./.github/workflows/missing.yml");
    let found = findings_with_related_location_texts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: found
            .iter()
            .filter(|finding| finding.finding.document == ".github/workflows/ci.yml")
            .map(|finding| (finding.finding.code.as_str(), finding.related_location_texts.clone()))
            .collect::<Vec<_>>(),
        expected: [(
            "called-workflow-fails-to-load",
            vec![(
                ".github/workflows/both.yml".to_owned(),
                "./.github/workflows/second.yml".to_owned()
            )],
        )]
    );
}

#[test]
fn a_workflow_that_calls_itself_forms_a_cycle() {
    let mut fixture = ProjectFixture::new();
    let again = fixture.workflow(
        ".github/workflows/again.yml",
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              call:
                uses: ./.github/workflows/again.yml
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/again.yml", again);
    let findings = findings_reported_through_calls(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: places_and_calls(&findings),
        expected: [(
            ".github/workflows/again.yml",
            "reusable-workflow-call-cycle",
            "./.github/workflows/again.yml",
            vec![],
        )]
    );
}

fn file_name_of_level(level: usize) -> String {
    format!(".github/workflows/level{level:02}.yml")
}

fn uses_of_level(level: usize) -> String {
    format!("./{}", file_name_of_level(level))
}

fn workflow_of_level(level: usize, levels: usize) -> String {
    let next = uses_of_level(level + 1);
    if level == levels {
        indoc! {r#"
            on: workflow_call
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo build
        "#}
        .to_owned()
    } else if level == 1 {
        formatdoc! {r#"
            on: push
            permissions: {{}}
            jobs:
              call:
                uses: {next}
              again:
                uses: {next}
        "#}
    } else {
        formatdoc! {r#"
            on: workflow_call
            permissions: {{}}
            jobs:
              call:
                uses: {next}
        "#}
    }
}

fn chain_of_workflows(levels: usize) -> Project {
    let mut fixture = ProjectFixture::new();
    let documents: Vec<_> = (1..=levels)
        .map(|level| {
            fixture.workflow(
                &file_name_of_level(level),
                &workflow_of_level(level, levels),
            )
        })
        .collect();
    for (level, document) in (1..=levels).zip(documents).skip(1) {
        fixture.resolve_jobs_to_workflow(&uses_of_level(level), document);
    }
    fixture.build()
}

#[test]
fn the_call_past_ten_nested_reusable_workflow_calls_is_reported_through_its_chain() {
    let chain_to_level_eleven: Vec<CallLocation> = (1..=10)
        .map(|level| {
            call_in_job(
                &file_name_of_level(level),
                "call",
                &uses_of_level(level + 1),
            )
        })
        .collect();
    let too_deep = (
        ".github/workflows/level11.yml",
        "reusable-workflow-nested-too-deeply",
        "./.github/workflows/level12.yml",
        chain_to_level_eleven,
    );
    for (levels, expected) in [
        (11, vec![]),
        (12, vec![too_deep.clone()]),
        (13, vec![too_deep.clone()]),
    ] {
        let findings = findings_reported_through_calls(&chain_of_workflows(levels), RULE);
        similar_asserts::assert_eq!(
            actual: places_and_calls(&findings),
            expected: expected,
            "{levels} workflows"
        );
    }
    let findings = findings_reported_through_calls(&chain_of_workflows(12), RULE);
    similar_asserts::assert_eq!(
        actual: findings[0].statement,
        expected: "this call is nested call 11 below the top-level workflow, and GitHub rejects more than 10 nested calls"
    );
    similar_asserts::assert_eq!(actual: findings[0].help, expected: None);
}

#[test]
fn a_literal_value_of_the_wrong_type_for_a_number_or_boolean_input_is_reported() {
    let findings = findings_in_caller_of(
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  timeout:
                    type: number
                    required: true
                  verbose:
                    type: boolean
                  label:
                    type: string
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo build
        "#},
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              wrong:
                uses: ./.github/workflows/called.yml
                with:
                  timeout: bananas
                  verbose: sometimes
                  label: 3
              right:
                uses: ./.github/workflows/called.yml
                with:
                  timeout: 30
                  verbose: true
                  label: text
              computed:
                uses: ./.github/workflows/called.yml
                with:
                  timeout: ${{ github.run_number }}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&findings),
        expected: [
            ("input-value-does-not-match-input-type", "bananas"),
            ("input-value-does-not-match-input-type", "sometimes"),
            (
                "input-value-does-not-match-input-type",
                "${{ github.run_number }}"
            ),
        ]
    );
}

#[test]
fn an_expression_whose_type_cannot_become_the_input_type_is_reported() {
    let cases = [
        ("qty", "${{ format('qty-{0}', github.run_id) }}", true),
        ("qty", "${{ true }}", true),
        ("qty", "${{ 'bananas' }}", true),
        ("qty", "${{ '5' }}", true),
        ("qty", "${{ null }}", true),
        ("qty", "${{ github.run_number }}", true),
        ("qty", "${{ 5 }}", false),
        ("qty", "${{ fromJSON('5') }}", false),
        ("qty", "${{ fromJSON(github.run_number) }}", false),
        ("flag", "${{ 1 }}", true),
        ("flag", "${{ 'true' }}", true),
        ("flag", "${{ github.ref_name }}", true),
        ("flag", "${{ false }}", false),
        ("label", "${{ 5 }}", false),
        ("label", "${{ true }}", false),
        ("label", "${{ null }}", false),
        ("label", "${{ github }}", true),
        ("label", "${{ github.event.commits }}", true),
    ];
    let reported: Vec<(&str, Vec<String>)> = cases
        .iter()
        .map(|(input, value, _)| {
            let findings = findings_in_caller_of(
                NUMBER_BOOLEAN_AND_STRING_INPUTS,
                &formatdoc! {r#"
                    on: push
                    permissions: {{}}
                    jobs:
                      call:
                        uses: ./.github/workflows/called.yml
                        with:
                          {input}: {value}
                "#},
            );
            (
                *input,
                findings.into_iter().map(|finding| finding.text).collect(),
            )
        })
        .collect();
    let expected: Vec<(&str, Vec<String>)> = cases
        .iter()
        .map(|(input, value, is_reported)| {
            let texts = if *is_reported {
                vec![(*value).to_owned()]
            } else {
                vec![]
            };
            (*input, texts)
        })
        .collect();
    similar_asserts::assert_eq!(actual: reported, expected: expected);
}

#[test]
fn a_text_value_for_a_number_or_boolean_input_suggests_from_json() {
    let findings = findings_in_caller_of(
        NUMBER_BOOLEAN_AND_STRING_INPUTS,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              text:
                uses: ./.github/workflows/called.yml
                with:
                  qty: ${{ github.run_number }}
              text-for-boolean:
                uses: ./.github/workflows/called.yml
                with:
                  flag: ${{ github.ref_name }}
              boolean:
                uses: ./.github/workflows/called.yml
                with:
                  qty: ${{ false }}
        "#},
    );
    let texts_and_wordings: Vec<(&str, &str, Option<&str>)> = findings
        .iter()
        .map(|finding| {
            (
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: texts_and_wordings,
        expected: [
            (
                "${{ github.run_number }}",
                "value of input \"qty\" must be a number, the type reusable workflow \"./.github/workflows/called.yml\" declares for it, and this ${{ }} yields a value of type string",
                Some("wrap the expression in fromJSON(...) to read the text as JSON"),
            ),
            (
                "${{ github.ref_name }}",
                "value of input \"flag\" must be true or false, the type reusable workflow \"./.github/workflows/called.yml\" declares for it, and this ${{ }} yields a value of type string",
                Some("wrap the expression in fromJSON(...) to read the text as JSON"),
            ),
            (
                "${{ false }}",
                "value of input \"qty\" must be a number, the type reusable workflow \"./.github/workflows/called.yml\" declares for it, and this ${{ }} yields a value of type bool",
                None,
            ),
        ]
    );
}

#[test]
fn an_input_expression_with_an_expression_error_gets_no_type_finding() {
    let findings = findings_in_caller_of(
        NUMBER_BOOLEAN_AND_STRING_INPUTS,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              unknown-property:
                uses: ./.github/workflows/called.yml
                with:
                  qty: ${{ github.no_such_property }}
              syntax-error:
                uses: ./.github/workflows/called.yml
                with:
                  qty: ${{ ( }}
        "#},
    );
    similar_asserts::assert_eq!(actual: codes_and_texts(&findings), expected: []);
}

#[test]
fn permissions_pass_through_an_intermediate_workflow_that_sets_none() {
    let mut fixture = ProjectFixture::new();
    let writer = fixture.workflow(
        ".github/workflows/writer.yml",
        indoc! {r#"
            on: workflow_call
            permissions:
              contents: write
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo build
        "#},
    );
    let middle = fixture.workflow(
        ".github/workflows/middle.yml",
        indoc! {r#"
            on: workflow_call
            jobs:
              call:
                uses: ./.github/workflows/writer.yml
        "#},
    );
    fixture.workflow(
        ".github/workflows/ci.yml",
        indoc! {r#"
            on: push
            permissions:
              contents: read
            jobs:
              direct:
                uses: ./.github/workflows/writer.yml
              through:
                uses: ./.github/workflows/middle.yml
        "#},
    );
    fixture.workflow(
        ".github/workflows/granting.yml",
        indoc! {r#"
            on: push
            permissions:
              contents: write
            jobs:
              through:
                uses: ./.github/workflows/middle.yml
        "#},
    );
    fixture.resolve_jobs_to_workflow("./.github/workflows/writer.yml", writer);
    fixture.resolve_jobs_to_workflow("./.github/workflows/middle.yml", middle);
    let findings = findings_reported_through_calls(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: places_and_calls(&findings),
        expected: [
            (
                ".github/workflows/middle.yml",
                "called-workflow-requests-more-permissions",
                "./.github/workflows/writer.yml",
                vec![call_in_job(
                    ".github/workflows/ci.yml",
                    "through",
                    "./.github/workflows/middle.yml",
                )],
            ),
            (
                ".github/workflows/ci.yml",
                "called-workflow-requests-more-permissions",
                "./.github/workflows/writer.yml",
                vec![],
            ),
        ]
    );
}
