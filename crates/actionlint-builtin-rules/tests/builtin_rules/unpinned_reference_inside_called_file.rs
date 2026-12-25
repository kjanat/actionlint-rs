use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::Severity;
use actionlint_project_model::Project;
use actionlint_rule_analysis::project_analysis::analyze;
use indoc::{formatdoc, indoc};

use crate::common::ProjectFixture;

const RULE: &str = "unpinned-reference-inside-called-file";

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

#[derive(Debug, Clone, PartialEq, Eq)]
struct FindingOnACallingLine {
    text: String,
    severity: Severity,
    statement: String,
    cause: String,
    help: String,
    found_inside: Vec<(String, String)>,
}

fn findings_on_calling_lines(project: &Project) -> Vec<FindingOnACallingLine> {
    let report = analyze(project, &builtin_rule_set().unwrap());
    similar_asserts::assert_eq!(actual: report.rule_defects, expected: []);
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == RULE)
        .map(|diagnostic| FindingOnACallingLine {
            text: project
                .source(diagnostic.origin().source)
                .unwrap()
                .slice(diagnostic.origin().span)
                .unwrap()
                .to_owned(),
            severity: diagnostic.severity(),
            statement: diagnostic.message().to_owned(),
            cause: diagnostic.cause().unwrap().to_owned(),
            help: diagnostic.help().unwrap().to_owned(),
            found_inside: diagnostic
                .found_inside()
                .iter()
                .map(|place| {
                    let source = project.source(place.source).unwrap();
                    (
                        source.name().to_owned(),
                        source.slice(place.span).unwrap().to_owned(),
                    )
                })
                .collect(),
        })
        .collect()
}

fn workflow_with_one_step(uses: &str) -> String {
    formatdoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: {uses}
    "#}
}

fn composite_action(steps: &str) -> String {
    let steps: String = steps.lines().map(|line| format!("    {line}\n")).collect();
    formatdoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
        {steps}"#}
}

#[test]
fn an_action_that_calls_others_by_tag_is_a_warning_under_a_commit_and_information_under_a_tag() {
    let manifest = composite_action(indoc! {r#"
        - uses: actions/cache@v4
        - uses: actions/checkout@v4
        - uses: actions/setup-node@0123456789abcdef0123456789abcdef01234567
        - uses: docker://alpine:3
    "#});
    let finding_of = |git_ref: &str| {
        let uses = format!("octo/shared@{git_ref}");
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", &workflow_with_one_step(&uses));
        fixture.remote_manifest("octo", "shared", git_ref, &uses, &manifest);
        findings_on_calling_lines(&fixture.build())
    };
    let finding = |git_ref: &str, severity, statement: &str| {
        FindingOnACallingLine {
        text: format!("octo/shared@{git_ref}"),
        severity,
        statement: statement.to_owned(),
        cause: "\"actions/cache@v4\" names a tag or a branch".to_owned(),
        help: "use a version that pins \"actions/cache\" to a commit, or ask for one at https://github.com/octo/shared/issues".to_owned(),
        found_inside: ["actions/cache@v4", "actions/checkout@v4", "docker://alpine:3"]
            .map(|uses| {
                (
                    format!("github.com/octo/shared/action.yml@{git_ref}"),
                    uses.to_owned(),
                )
            })
            .to_vec(),
    }
    };
    similar_asserts::assert_eq!(
        actual: [finding_of(COMMIT), finding_of("v1")],
        expected: [
            [finding(
                COMMIT,
                Severity::Warning,
                "action \"octo/shared\" is pinned to a commit and runs code that can still change"
            )],
            [finding(
                "v1",
                Severity::Information,
                "action \"octo/shared@v1\" runs code that can change without a new version of \"octo/shared\""
            )],
        ]
    );
}

const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn a_container_image_without_a_digest_is_an_unpinned_place_in_a_step_and_as_the_image_of_an_action()
{
    let uses = format!("octo/shared@{COMMIT}");
    let wordings = |manifest: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", &workflow_with_one_step(&uses));
        fixture.remote_manifest("octo", "shared", COMMIT, &uses, manifest);
        findings_on_calling_lines(&fixture.build())
            .into_iter()
            .map(|finding| {
                (
                    finding.severity,
                    finding.cause,
                    finding.help,
                    finding.found_inside,
                )
            })
            .collect::<Vec<_>>()
    };
    let docker_action = |image: &str| {
        formatdoc! {r#"
            name: n
            description: d
            runs:
              using: docker
              image: {image}
              pre-entrypoint: before.sh
        "#}
    };
    let unpinned = |image: &str| {
        vec![(
            Severity::Warning,
            format!("container image \"{image}\" has no digest"),
            format!(
                "use a version that pins \"{image}\" to a digest, or ask for one at https://github.com/octo/shared/issues"
            ),
            vec![(
                format!("github.com/octo/shared/action.yml@{COMMIT}"),
                image.to_owned(),
            )],
        )]
    };
    similar_asserts::assert_eq!(
        actual: [
            wordings(&composite_action("- uses: docker://alpine:3")),
            wordings(&docker_action("docker://alpine:latest")),
            wordings(&composite_action(&format!("- uses: docker://alpine@{DIGEST}"))),
            wordings(&docker_action(&format!("docker://alpine@{DIGEST}"))),
            wordings(&docker_action("Dockerfile")),
        ],
        expected: [
            unpinned("docker://alpine:3"),
            unpinned("docker://alpine:latest"),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ]
    );
}

#[test]
fn a_sibling_at_the_version_of_an_unpinned_call_is_part_of_it_and_its_own_calls_are_read() {
    let places = |git_ref: &str| {
        let outer = format!("octo/tools/outer@{git_ref}");
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", &workflow_with_one_step(&outer));
        fixture.remote_manifest(
            "octo",
            "tools",
            git_ref,
            &outer,
            &composite_action(indoc! {r#"
                - uses: Octo/tools/inner@v1
                - uses: octo/tools/inner@v2
            "#}),
        );
        fixture.remote_manifest(
            "octo",
            "tools",
            "v1",
            "Octo/tools/inner@v1",
            &composite_action("- uses: actions/cache@v4"),
        );
        findings_on_calling_lines(&fixture.build())
            .into_iter()
            .map(|finding| {
                let texts: Vec<String> = finding
                    .found_inside
                    .into_iter()
                    .map(|(_, text)| text)
                    .collect();
                (finding.severity, texts)
            })
            .collect::<Vec<_>>()
    };
    let texts = |texts: [&str; 2]| texts.map(str::to_owned).to_vec();
    similar_asserts::assert_eq!(
        actual: [places("v1"), places(COMMIT)],
        expected: [
            vec![(
                Severity::Information,
                texts(["octo/tools/inner@v2", "actions/cache@v4"])
            )],
            vec![(
                Severity::Warning,
                texts(["Octo/tools/inner@v1", "octo/tools/inner@v2"])
            )],
        ]
    );
}

#[test]
fn a_tag_behind_a_condition_that_cannot_hold_for_the_call_gives_no_finding() {
    let manifest = composite_action(indoc! {r#"
        - if: runner.os == 'Windows'
          uses: actions/cache@v4
        - if: false
          uses: actions/checkout@v4
    "#});
    let uses = format!("octo/shared@{COMMIT}");
    let number_of_findings = |runner: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow(
            "workflow.yml",
            &workflow_with_one_step(&uses).replace("ubuntu-latest", runner),
        );
        fixture.remote_manifest("octo", "shared", COMMIT, &uses, &manifest);
        findings_on_calling_lines(&fixture.build()).len()
    };
    similar_asserts::assert_eq!(
        actual: ["ubuntu-latest", "windows-latest"].map(number_of_findings),
        expected: [0, 1]
    );
}

#[test]
fn a_tag_behind_a_pinned_action_is_found_and_one_behind_a_tag_is_not_listed() {
    let outer = format!("octo/outer@{COMMIT}");
    let inner = format!("octo/inner@{COMMIT}");
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow_with_one_step(&outer));
    fixture.remote_manifest(
        "octo",
        "outer",
        COMMIT,
        &outer,
        &composite_action(&format!("- uses: {inner}")),
    );
    fixture.remote_manifest(
        "octo",
        "inner",
        COMMIT,
        &inner,
        &composite_action("- uses: octo/moving@v1"),
    );
    fixture.remote_manifest(
        "octo",
        "moving",
        "v1",
        "octo/moving@v1",
        &composite_action("- uses: actions/cache@v4"),
    );
    let findings = findings_on_calling_lines(&fixture.build());
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.found_inside.clone(), finding.help.as_str()))
            .collect::<Vec<_>>(),
        expected: [(
            vec![(
                format!("github.com/octo/inner/action.yml@{COMMIT}"),
                "octo/moving@v1".to_owned()
            )],
            "use a version that pins \"octo/moving\" to a commit, or ask for one at https://github.com/octo/inner/issues",
        )]
    );
}

#[test]
fn a_pinned_reusable_workflow_that_calls_an_action_by_tag_is_a_warning() {
    let uses = format!("octo/flows/.github/workflows/build.yml@{COMMIT}");
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &formatdoc! {r#"
            on: push
            jobs:
              call:
                uses: {uses}
        "#},
    );
    fixture.remote_workflow(
        "octo",
        "flows",
        COMMIT,
        &uses,
        indoc! {r#"
            on: workflow_call
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings_on_calling_lines(&fixture.build())
            .into_iter()
            .map(|finding| (finding.severity, finding.statement))
            .collect::<Vec<_>>(),
        expected: [(
            Severity::Warning,
            "reusable workflow \"octo/flows/.github/workflows/build.yml\" is pinned to a commit and runs code that can still change".to_owned(),
        )]
    );
}
