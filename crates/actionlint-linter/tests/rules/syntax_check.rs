use crate::common::Finding;
use crate::common::applied_fix;
use crate::common::applied_manifest_fixes;
use crate::common::applied_workflow_fixes;
use crate::common::manifest_findings;
use crate::common::rule_code_and_text_of_every_workflow_finding;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::GithubRejection;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::formatdoc;
use indoc::indoc;

const RULE: &str = "syntax-check";

fn codes_and_texts(findings: &[Finding]) -> Vec<(&str, &str)> {
    findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect()
}

#[test]
fn an_anchor_in_an_action_manifest_is_reported_only_as_a_dialect_violation() {
    let manifest = indoc! {r#"
        name: &unused n
        description: &twice d
        author: &twice a
        runs:
          using: composite
          steps: []
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&manifest_findings(manifest, RULE)),
        expected: [
            ("file-dialect-violation", "&unused"),
            ("file-dialect-violation", "&twice"),
            ("file-dialect-violation", "&twice"),
        ]
    );
    let workflow = indoc! {r#"
        name: &unused n
        on: &twice push
        run-name: &twice r
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&workflow_findings(workflow, RULE)),
        expected: [
            ("unused-anchor", "&unused"),
            ("unused-anchor", "&twice"),
            ("duplicate-anchor", "&twice"),
            ("unused-anchor", "&twice"),
        ]
    );
}

#[test]
fn lowering_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            nmae: ci
            jobs:
              test:
                runs-on: ubuntu-latest
                timeout-minutes: [1]
                steps:
                  - run: echo
                    uses: actions/checkout@v4
                  - shell: bash
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&findings),
        expected: [
            ("unknown-key", "nmae"),
            ("wrong-value-shape", "[1]"),
            (
                "ambiguous-step-kind",
                "run: echo\n        uses: actions/checkout@v4"
            ),
            ("missing-one-of-keys", "shell: bash"),
        ]
    );
}

#[test]
fn template_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.sha
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&findings),
        expected: [("invalid-template", "${{ github.sha")]
    );
}

#[test]
fn yaml_syntax_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings("on: [push\n", RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .filter(|finding| finding.code == "unterminated-flow-collection")
            .map(|finding| {
                (
                    finding.code.as_str(),
                    finding.text.as_str(),
                    finding.message.as_str(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [(
            "unterminated-flow-collection",
            "[",
            "this bracket is never closed"
        )]
    );
}

#[test]
fn yaml_syntax_problems_are_reported_by_their_github_verdict_in_each_document_kind() {
    let workflow = |env: &str| {
        indoc::formatdoc! {r#"
            on: push
            env:
              {env}
        "#}
    };
    let manifest = |branding: &str| {
        indoc::formatdoc! {r#"
            name: n
            description: d
            runs:
              using: node24
              main: index.js
            branding:
              {branding}
        "#}
    };
    let verdict_codes = [
        "colon-inside-flow-plain-scalar",
        "non-specific-tag",
        "comment-without-preceding-whitespace",
    ];
    let reported = |findings: Vec<Finding>| {
        findings
            .into_iter()
            .map(|finding| finding.code)
            .filter(|code| verdict_codes.contains(&code.as_str()))
            .collect::<Vec<_>>()
    };
    let cases = [
        (DocumentKind::Workflow, "a: { b: c:d }", vec![]),
        (DocumentKind::Workflow, "e: ! f", vec![]),
        (DocumentKind::Workflow, "a: 'b'#c", vec![]),
        (
            DocumentKind::ActionManifest,
            "a: { b: c:d }",
            vec!["colon-inside-flow-plain-scalar"],
        ),
        (
            DocumentKind::ActionManifest,
            "e: ! f",
            vec!["non-specific-tag"],
        ),
        (DocumentKind::ActionManifest, "a: 'b'#c", vec![]),
    ];
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(document, entry, _)| {
                let findings = match document {
                    DocumentKind::Workflow => workflow_findings(&workflow(entry), RULE),
                    DocumentKind::ActionManifest => manifest_findings(&manifest(entry), RULE),
                };
                (*document, *entry, reported(findings))
            })
            .collect::<Vec<_>>(),
        expected: cases
            .iter()
            .map(|(document, entry, codes)| {
                (
                    *document,
                    *entry,
                    codes.iter().map(|code| (*code).to_owned()).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_file_without_a_yaml_document_is_rejected_as_a_workflow_and_fails_the_step_as_an_action_manifest()
 {
    let workflow_rejected = (
        "no-yaml-document".to_owned(),
        "this workflow file is empty".to_owned(),
        Some("a workflow needs \"on\" and \"jobs\"".to_owned()),
    );
    let manifest_failing_its_step = (
        "no-yaml-document".to_owned(),
        "this action file is empty".to_owned(),
        Some("an action needs \"name\", \"description\" and \"runs\"".to_owned()),
    );
    let control = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          probe:
            runs-on: ubuntu-slim
            steps:
              - run: echo push-reached-workflows
    "#};
    let cases = [
        (DocumentKind::Workflow, "", vec![workflow_rejected.clone()]),
        (
            DocumentKind::Workflow,
            "# probe workflow file with only a comment\n",
            vec![workflow_rejected],
        ),
        (DocumentKind::Workflow, control, vec![]),
        (
            DocumentKind::ActionManifest,
            "",
            vec![manifest_failing_its_step.clone()],
        ),
        (
            DocumentKind::ActionManifest,
            "# only a comment\n",
            vec![manifest_failing_its_step],
        ),
    ];
    let reported = |document: DocumentKind, input: &str| {
        let findings = match document {
            DocumentKind::Workflow => workflow_findings(input, RULE),
            DocumentKind::ActionManifest => manifest_findings(input, RULE),
        };
        findings
            .into_iter()
            .map(|finding| (finding.code, finding.message, finding.help))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(document, input, _)| (*document, *input, reported(*document, input)))
            .collect::<Vec<_>>(),
        expected: cases
            .iter()
            .map(|(document, input, expected)| (*document, *input, expected.clone()))
            .collect::<Vec<_>>(),
    );
}

#[test]
fn an_unknown_key_with_one_close_valid_key_is_renamed_to_it() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs_on: ubuntu-latest
                    timeout-minuts: 5
                    steps:
                      - run: echo
            "#},
            RULE,
        ),
        expected: [
            applied_fix(
                "Rename \"runs_on\" to \"runs-on\"",
                FixApplicability::Safe,
                indoc! {r#"
                    on: push
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                        timeout-minuts: 5
                        steps:
                          - run: echo
                "#},
                &["unknown-key"],
            ),
            applied_fix(
                "Rename \"timeout-minuts\" to \"timeout-minutes\"",
                FixApplicability::NeedsReview,
                indoc! {r#"
                    on: push
                    jobs:
                      test:
                        runs_on: ubuntu-latest
                        timeout-minutes: 5
                        steps:
                          - run: echo
                "#},
                &["unknown-key", "missing-required-key"],
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {r#"
                on:
                  push:
                    branchs: [main]
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            RULE,
        ),
        expected: [applied_fix(
            "Rename \"branchs\" to \"branches\"",
            FixApplicability::NeedsReview,
            indoc! {r#"
                on:
                  push:
                    branches: [main]
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            &[],
        )]
    );
}

#[test]
fn two_unknown_keys_of_one_mapping_close_to_one_key_get_renames_that_need_review() {
    let workflow = |first: &str, second: &str| {
        formatdoc! {r#"
            on: push
            jobs:
              test:
                {first}: ubuntu-latest
                {second}: ubuntu-latest
                steps:
                  - run: echo
        "#}
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow("runs_on", "runs-o"), RULE),
        expected: [
            applied_fix(
                "Rename \"runs_on\" to \"runs-on\"",
                FixApplicability::NeedsReview,
                &workflow("runs-on", "runs-o"),
                &["unknown-key"],
            ),
            applied_fix(
                "Rename \"runs-o\" to \"runs-on\"",
                FixApplicability::NeedsReview,
                &workflow("runs_on", "runs-on"),
                &["unknown-key"],
            ),
        ]
    );
}

#[test]
fn an_unknown_key_gets_no_rename_to_a_tied_key_a_key_of_the_mapping_or_through_quotes() {
    let input = indoc! {r#"
        on:
          push:
            tazhs-ignore: [docs]
        jobs:
          test:
            runs-on: ubuntu-latest
            runs_on: ubuntu-latest
            "timeout-minuts": 5
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&workflow_findings(input, RULE)),
        expected: [
            ("unknown-key", "tazhs-ignore"),
            ("unknown-key", "runs_on"),
            ("unknown-key", "\"timeout-minuts\""),
        ]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(input, RULE), expected: []);
}

#[test]
fn an_unknown_event_with_one_close_event_name_is_renamed_to_it() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {r#"
                on: [push, pull_requst]
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            RULE,
        ),
        expected: [applied_fix(
            "Rename \"pull_requst\" to \"pull_request\"",
            FixApplicability::NeedsReview,
            indoc! {r#"
                on: [push, pull_request]
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            &[],
        )]
    );
}

#[test]
fn two_unknown_events_close_to_one_event_get_renames_that_need_review() {
    let workflow = |events: &str| {
        formatdoc! {r#"
            on: [{events}]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#}
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow("pull-request, pull_requst"), RULE),
        expected: [
            applied_fix(
                "Rename \"pull-request\" to \"pull_request\"",
                FixApplicability::NeedsReview,
                &workflow("pull_request, pull_requst"),
                &["unknown-event"],
            ),
            applied_fix(
                "Rename \"pull_requst\" to \"pull_request\"",
                FixApplicability::NeedsReview,
                &workflow("pull-request, pull_request"),
                &["unknown-event"],
            ),
        ]
    );
}

#[test]
fn an_unknown_event_between_two_equally_close_events_or_next_to_its_candidate_gets_no_rename() {
    let input = indoc! {r#"
        on:
          workflow_ral:
          issue_coment:
          issue_comment:
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&workflow_findings(input, RULE)),
        expected: [
            ("unknown-event", "workflow_ral"),
            ("unknown-event", "issue_coment"),
        ]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(input, RULE), expected: []);
}

#[test]
fn a_disallowed_value_with_one_close_allowed_value_is_renamed_to_it() {
    let manifest = |using: &str| {
        formatdoc! {r#"
            name: n
            description: d
            runs:
              using: {using}
              image: Dockerfile
        "#}
    };
    similar_asserts::assert_eq!(
        actual: applied_manifest_fixes(&manifest("dokcer"), RULE),
        expected: [applied_fix(
            "Rename \"dokcer\" to \"docker\"",
            FixApplicability::NeedsReview,
            &manifest("docker"),
            &[],
        )]
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&manifest_findings(&manifest("node22"), RULE)),
        expected: [("disallowed-value", "node22")]
    );
    similar_asserts::assert_eq!(actual: applied_manifest_fixes(&manifest("node22"), RULE), expected: []);
}

#[test]
fn a_registry_image_without_the_docker_prefix_gets_the_prefix() {
    similar_asserts::assert_eq!(
        actual: applied_manifest_fixes(
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: docker
                  image: alpine:3
            "#},
            RULE,
        ),
        expected: [applied_fix(
            "Write \"docker://alpine:3\"",
            FixApplicability::Safe,
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: docker
                  image: docker://alpine:3
            "#},
            &[],
        )]
    );
}

#[test]
fn a_path_in_this_repository_with_a_ref_loses_the_ref() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: $/actions/setup@v1
            "#},
            RULE,
        ),
        expected: [applied_fix(
            "Delete \"@v1\"",
            FixApplicability::NeedsReview,
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: $/actions/setup
            "#},
            &[],
        )]
    );
}

#[test]
fn a_manifest_form_that_only_the_runner_rejects_is_rejected_when_github_loads_the_file() {
    let syntax_check = actionlint_linter::rules::builtin_rule_set()
        .unwrap()
        .declarations()
        .into_iter()
        .find(|declaration| declaration.id().as_str() == RULE)
        .unwrap();
    let rejection_of = |name: &str| {
        syntax_check
            .codes()
            .iter()
            .find(|declared| declared.code.as_str() == name)
            .map(|declared| declared.github_rejection)
    };
    let loaded_by_the_runner = [
        "content-after-document-root",
        "non-specific-tag",
        "colon-inside-flow-plain-scalar",
        "missing-document-start-marker",
        "unknown-key",
    ];
    similar_asserts::assert_eq!(
        actual: loaded_by_the_runner.map(rejection_of),
        expected: [Some(Some(GithubRejection::WhenGithubLoadsTheFile)); 5]
    );
}

/// The runner schema `action_yaml.json` gives the action root and an input a `loose-key-type`,
/// and the root a `loose-value-type` of `any`, which `branding` falls under.
#[test]
fn an_extra_key_of_the_root_an_input_or_branding_is_information_and_elsewhere_fails_the_job() {
    let manifest = include_str!("fixtures/extra-and-unknown-keys-action.yml");
    let reported: Vec<(String, String, String, Option<String>)> = manifest_findings(manifest, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect();
    let extra = |key: &str, place: &str| {
        (
            "extra-key".to_owned(),
            key.to_owned(),
            format!("GitHub ignores key \"{key}\", {place} has no such key"),
            None,
        )
    };
    let unknown = |key: &str, place: &str, valid: &str| {
        (
            "unknown-key".to_owned(),
            key.to_owned(),
            format!("unknown key \"{key}\" in {place}"),
            Some(format!("valid keys are {valid}")),
        )
    };
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
            extra("links", "the action manifest"),
            extra("shade", "branding"),
            extra("type", "an action input"),
            unknown("type", "an action output", "\"description\", \"value\""),
            unknown("timeout", "runs of a composite action", "\"using\", \"steps\""),
            unknown(
                "note",
                "a run step of a composite action",
                "\"name\", \"id\", \"if\", \"run\", \"env\", \"continue-on-error\", \"working-directory\", \"shell\""
            ),
            unknown(
                "note",
                "a uses step of a composite action",
                "\"name\", \"id\", \"if\", \"uses\", \"continue-on-error\", \"with\", \"env\""
            ),
        ]
    );
}

/// GitHub run 49587896510 rejected a workflow file with "You have an error in your yaml syntax on
/// line 9" and named no later line.
#[test]
fn a_workflow_with_a_yaml_syntax_error_reports_that_error_and_no_other_finding() {
    let found = rule_code_and_text_of_every_workflow_finding(indoc! {r#"
        on: push
        jobs:
          empty:
            runs-on: [ubuntu-latest
          broken:
            runs-on: ubuntu-latest
            steps:
              - run: foo:
              - run: echo ${{ github.nope }}
    "#});
    similar_asserts::assert_eq!(
        actual: found,
        expected: [(
            "syntax-check".to_owned(),
            "unterminated-flow-collection".to_owned(),
            "[".to_owned()
        )]
    );
}

#[test]
fn an_unterminated_flow_collection_gets_one_finding_at_its_bracket() {
    let manifest = indoc! {r#"
        name: Local
        description: Local action
        runs:
          using: node20
          main: [index.js
    "#};
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
                shell: [bash
    "#};
    similar_asserts::assert_eq!(
        actual: [
            codes_and_texts(&manifest_findings(manifest, RULE)),
            codes_and_texts(&workflow_findings(workflow, RULE)),
        ],
        expected: [
            vec![("unterminated-flow-collection", "[")],
            vec![("unterminated-flow-collection", "[")],
        ]
    );
}

/// GitHub loads a matrix whose `${{ insert }}` repeats the axis `os`, before or after the literal
/// axis, and fails the run at startup.
#[test]
fn an_inserted_key_that_repeats_a_literal_key_is_reported_in_either_order() {
    let inserted_after = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                os: [a]
                ${{ insert }}:
                  os: [b]
            steps:
              - run: echo
    "#};
    let inserted_before = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            strategy:
              matrix:
                ${{ insert }}:
                  os: [b]
                os: [a]
            steps:
              - run: echo
    "#};
    let finding = |text: &str| {
        workflow_findings(text, RULE)
            .into_iter()
            .map(|finding| (finding.code, finding.text, finding.message))
            .collect::<Vec<_>>()
    };
    let repeated_os = || {
        vec![(
            "inserted-key-repeats-a-key".to_owned(),
            "os".to_owned(),
            "inserted key \"os\" is already in this mapping".to_owned(),
        )]
    };
    similar_asserts::assert_eq!(
        actual: [finding(inserted_after), finding(inserted_before)],
        expected: [repeated_os(), repeated_os()]
    );
}

#[test]
fn an_event_key_without_a_space_after_its_colon_gets_the_space() {
    let workflow = |triggers: &str| {
        formatdoc! {r#"
            on: {triggers}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: make
        "#}
    };
    for (written, fixed) in [
        ("{push: {}, pull_request:}", "{push: {}, pull_request: }"),
        ("{pull_request:, push: {}}", "{pull_request: , push: {}}"),
    ] {
        similar_asserts::assert_eq!(
            actual: workflow_findings(&workflow(written), RULE)
                .into_iter()
                .map(|finding| (finding.message, finding.help))
                .collect::<Vec<_>>(),
            expected: [(r#"missing space after "pull_request:""#.to_owned(), None)],
            "{written}"
        );
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow(written), RULE),
            expected: [applied_fix(
                r#"Write a space after "pull_request:""#,
                FixApplicability::Safe,
                &workflow(fixed),
                &[]
            )],
            "{written}"
        );
    }
}

#[test]
fn a_shortened_key_becomes_the_whole_key() {
    let workflow = |key: &str| {
        formatdoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: make
                    {key}: src
        "#}
    };
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(&workflow("working-dir"), RULE),
        expected: [applied_fix(
            r#"Rename "working-dir" to "working-directory""#,
            FixApplicability::NeedsReview,
            &workflow("working-directory"),
            &[]
        )]
    );
}

#[test]
fn a_value_that_github_cannot_use_is_named_by_its_key_its_place_in_a_list_or_its_text() {
    for (steps, message) in [
        (
            "[echo]",
            r#"item 1 of "steps" must be a mapping, this is a string"#,
        ),
        (
            "[{run: make}, 5]",
            r#"item 2 of "steps" must be a mapping, this is a number"#,
        ),
        (
            "[{run: [make]}]",
            r#""run" must be a string, this is a list"#,
        ),
        (
            "[{uses: checkout@v4}]",
            r#""checkout@v4" has no owner, write it as owner/repo@ref"#,
        ),
        (
            "[{uses: actions/checkout}]",
            r#""actions/checkout" has no version, write it as owner/repo@ref"#,
        ),
        (
            "[{uses: actions/checkout@v4@v5}]",
            r#""actions/checkout@v4@v5" has more than one "@""#,
        ),
        (
            "[{run: make, name: !!int never}]",
            r#""never" is not an integer, its YAML tag says it is"#,
        ),
        (
            "[{run: \"${{ github.ref == 'main }}\"}]",
            r#"a single quote in this expression is never closed, so "}}" is part of the text"#,
        ),
    ] {
        let text = formatdoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps: {steps}
        "#};
        similar_asserts::assert_eq!(
            actual: workflow_findings(&text, RULE)
                .into_iter()
                .map(|finding| finding.message)
                .collect::<Vec<_>>(),
            expected: [message.to_owned()],
            "{steps}"
        );
    }
}
