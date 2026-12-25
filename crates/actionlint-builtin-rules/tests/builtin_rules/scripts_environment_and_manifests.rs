use crate::common::{
    ProjectFixture, applied_fix, applied_manifest_fixes, findings, manifest_findings, texts,
    workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::{formatdoc, indoc};

fn workflow_and_composite(
    workflow_step: &str,
    composite_step: &str,
    rule: &str,
) -> Vec<crate::common::Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        &formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                {workflow_step}"#
        ),
    );
    fixture.manifest(
        "action.yml",
        &formatdoc!(
            r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
            {composite_step}"#
        ),
    );
    findings(&fixture.build(), rule)
}

fn single_run(script: &str) -> Vec<String> {
    let text = formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: {}
        "#,
        serde_like_quote(script)
    );
    workflow_findings(&text, "deprecated-commands")
        .into_iter()
        .map(|finding| finding.text)
        .collect()
}

fn serde_like_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[test]
fn deprecated_commands_reports_job_steps_and_composite_steps() {
    let findings = workflow_and_composite(
        "      - run: echo \"::set-output name=result::42\"\n",
        concat!(
            "    - run: |\n",
            "        echo \"::add-path::/opt/bin\"\n",
            "      shell: bash\n",
        ),
        "deprecated-commands",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "deprecated-workflow-command", "set-output"),
            ("action.yml", "deprecated-workflow-command", "add-path"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "workflow command \"set-output\" is disabled on GitHub Actions"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("write `echo \"{name}={value}\" >> \"$GITHUB_OUTPUT\"` instead")
    );
}

/// The cases follow `TestRuleDeprecatedCommandsDetectTargetCommands` of the Go implementation.
///
/// - [`deprecated-commands-scan_test.go`, line 58][go-cases]
///
/// [go-cases]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/deprecated-commands-scan_test.go#L58
#[test]
fn deprecated_commands_follow_the_go_scanner_cases() {
    let cases: [(&str, &[&str]); 15] = [
        ("::save-state name=foo::42", &["save-state"]),
        ("::set-output name=foo::42", &["set-output"]),
        ("::set-env name=foo::42", &["set-env"]),
        ("::add-path::/path/to/foo", &["add-path"]),
        ("hello::set-output name=foo::42 world", &["set-output"]),
        (
            "::set-output name=foo::42 ::set-output name=bar::xxx",
            &["set-output", "set-output"],
        ),
        (
            "::set-output name=foo::42 ::add-path::/path/to/foo ::save-state name=foo::42",
            &["set-output", "add-path", "save-state"],
        ),
        (
            "hello::set-output name=foo::42 how ::add-path::/path/to/foo are ::save-state name=foo::42 you",
            &["set-output", "add-path", "save-state"],
        ),
        ("::set-output hello name=foo::42", &[]),
        ("::set-output    \t\t    name=foo::42", &["set-output"]),
        ("", &[]),
        ("echo 'do not use set-output!'", &[]),
        ("::save-state name=foo_bar-woo::42", &["save-state"]),
        ("::save-state name=-foo::42", &[]),
        ("::save-state myname=foo::42", &[]),
    ];
    for (script, expected) in cases {
        similar_asserts::assert_eq!(actual: single_run(script), expected: expected, "{script}");
    }
}

#[test]
fn empty_run_reports_job_steps_and_composite_steps() {
    let findings = workflow_and_composite(
        concat!("      - run:\n", "      - run: ''\n", "      - run: echo\n",),
        concat!("    - run: ' '\n", "      shell: bash\n",),
        "empty-run",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "empty-run-script", "run:"),
            ("workflow.yml", "empty-run-script", "''"),
            ("action.yml", "empty-run-script", "' '"),
        ]
    );
}

#[test]
fn env_var_reports_every_environment_block() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            env:
              BAD NAME: x
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  A=B: x
                container:
                  image: alpine
                  env:
                    'C&D': x
                services:
                  cache:
                    image: redis
                    env:
                      "E\tF": x
                steps:
                  - run: echo
                    env:
                      GOOD_NAME: x
                      'G H': x
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
                  env:
                    'I J': x
        "#},
    );
    fixture.manifest(
        "container/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: docker
              image: Dockerfile
              env:
                'K=L': x
        "#},
    );
    let findings = findings(&fixture.build(), "env-var");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "invalid-environment-variable-name",
                "BAD NAME"
            ),
            ("workflow.yml", "invalid-environment-variable-name", "A=B"),
            ("workflow.yml", "invalid-environment-variable-name", "'C&D'"),
            (
                "workflow.yml",
                "invalid-environment-variable-name",
                "\"E\\tF\""
            ),
            ("workflow.yml", "invalid-environment-variable-name", "'G H'"),
            ("action.yml", "invalid-environment-variable-name", "'I J'"),
            (
                "container/action.yml",
                "invalid-environment-variable-name",
                "'K=L'"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "environment variable name \"BAD NAME\" contains U+0020"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("a name cannot contain \"&\", \"=\", U+0020 or U+0009")
    );
}

#[test]
fn empty_job_reports_jobs_without_steps() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              empty:
                runs-on: ubuntu-latest
                steps: []
              call:
                uses: ./.github/workflows/called.yml
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "empty-job",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "job-without-steps", "empty")]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "job \"empty\" has no steps and calls no reusable workflow, and GitHub Actions rejects such a job"
    );
}

#[test]
fn empty_job_skips_a_job_whose_steps_a_yaml_syntax_error_swallowed() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: [ubuntu-latest
                steps:
                  - run: echo
        "#},
        "empty-job",
    );
    similar_asserts::assert_eq!(actual: texts(&findings), expected: []);
}

#[test]
fn empty_job_skips_a_job_that_the_runner_event_limit_cut_off_before_its_steps() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    include:
                      - a: &a [x, x, x, x, x, x, x, x, x, x]
                        b: &b [*a, *a, *a, *a, *a, *a, *a, *a, *a, *a]
                        c: &c [*b, *b, *b, *b, *b, *b, *b, *b, *b, *b]
                        d: &d [*c, *c, *c, *c, *c, *c, *c, *c, *c, *c]
                        e: &e [*d, *d, *d, *d, *d, *d, *d, *d, *d, *d]
                        f: [*e, *e, *e, *e, *e, *e, *e, *e, *e, *e]
                steps:
                  - run: echo
        "#},
        "empty-job",
    );
    similar_asserts::assert_eq!(actual: texts(&findings), expected: []);
}

/// GitHub run 49587809541 rejected `on: {}` at load: "No event triggers defined in `on`".
#[test]
fn empty_triggers_reports_an_on_section_without_events() {
    let findings = workflow_findings(
        indoc! {r#"
            on: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "empty-triggers",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "workflow-without-triggers", "{}")]
    );
    similar_asserts::assert_eq!(
        actual: (findings[0].message.as_str(), findings[0].help.as_deref()),
        expected: (
            "on defines no event trigger, and GitHub rejects the workflow file",
            Some("name an event under on, such as push or workflow_dispatch"),
        )
    );
}

/// GitHub run 49587897319 ran a workflow with `defaults: {}`.
#[test]
fn empty_defaults_reports_a_run_mapping_without_setting_and_skips_defaults_without_run() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            defaults:
              run: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                defaults: {}
                steps:
                  - run: echo
              other:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: bash
                steps:
                  - run: echo
              null-defaults:
                runs-on: ubuntu-latest
                defaults:
                steps:
                  - run: echo
        "#},
        "empty-defaults",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "defaults-without-setting", "run: {}")]
    );
}

/// GitHub run 51735185065 ran the step of a job with `defaults.run: {}` under `bash -e {0}` in a
/// workflow with `defaults.run.shell: sh`.
#[test]
fn empty_defaults_skips_a_job_that_clears_the_run_defaults_of_its_workflow() {
    let reported_in_a_job_under = |workflow_defaults: &str| {
        let findings = workflow_findings(
            &formatdoc! {r#"
                on: push
                defaults: {workflow_defaults}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    defaults: {{run: {{   }}}}
                    steps:
                      - run: echo
            "#},
            "empty-defaults",
        );
        texts(&findings)
            .iter()
            .map(|(_, _, text)| (*text).to_owned())
            .collect::<Vec<String>>()
    };
    let job_block = "{run: {   }}".to_owned();
    similar_asserts::assert_eq!(
        actual: [
            "{run: {shell: sh}}",
            "{run: {working-directory: /tmp}}",
            "{run: '${{ fromJSON(vars.RUN_DEFAULTS) }}'}",
            "{run: '${{ vars.RUN }}-${{ vars.DEFAULTS }}'}",
            "{run: {}}",
            "{}",
        ]
        .map(reported_in_a_job_under),
        expected: [
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec!["{run: {}}".to_owned(), job_block.clone()],
            vec![job_block],
        ]
    );
}

/// GitHub run 49587860052 rejected `defaults:` with a null value at the null value.
#[test]
fn null_defaults_get_one_finding_at_the_null_value() {
    similar_asserts::assert_eq!(
        actual: crate::common::rule_code_and_text_of_every_workflow_finding(indoc! {r#"
            on: push
            permissions: {}
            defaults:
            jobs:
              test:
                runs-on: ubuntu-latest
                timeout-minutes: 5
                steps:
                  - run: echo
        "#}),
        expected: [(
            "syntax-check".to_owned(),
            "wrong-value-shape".to_owned(),
            String::new()
        )]
    );
}

/// GitHub rejects an unknown key under `defaults.run`, and the unknown-key finding covers it.
///
/// ```yaml
/// defaults:
///   run:
///     invalid_key: bash
/// ```
///
/// GitHub said "Unexpected value 'invalid_key'" at the key.
#[test]
fn empty_defaults_skips_a_run_mapping_that_holds_an_unknown_key() {
    let workflow = indoc! {r#"
        on: push
        defaults:
          run:
            invalid_key: bash
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(workflow, "empty-defaults")),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(workflow, "syntax-check")),
        expected: [("workflow.yml", "unknown-key", "invalid_key")]
    );
}

#[test]
fn cache_write_untrusted_reports_workflow_and_job_cache_modes() {
    let findings = workflow_findings(
        indoc! {r#"
            on: [push, pull_request_target, issue_comment]
            cache-mode: write
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              writer:
                runs-on: ubuntu-latest
                cache-mode: write-only
                steps:
                  - run: echo
              with-blank-condition:
                if: ${{ '' }}
                runs-on: ubuntu-latest
                cache-mode: write
                steps:
                  - run: echo
              guarded:
                if: github.event_name == 'push'
                runs-on: ubuntu-latest
                cache-mode: write
                steps:
                  - run: echo
        "#},
        "cache-write-untrusted",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "cache-writes-on-low-trust-trigger", "write"),
            (
                "workflow.yml",
                "cache-writes-on-low-trust-trigger",
                "write-only"
            ),
            ("workflow.yml", "cache-writes-on-low-trust-trigger", "write"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "cache-mode grants cache writes, and the low-trust \"issue_comment\", \"pull_request_target\" events start this workflow, so untrusted input can poison caches that privileged workflows restore"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("set cache-mode to read or none")
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: [push, pull_request]
                cache-mode: write
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "cache-write-untrusted"
        ),
        expected: []
    );
}

#[test]
fn a_workflow_cache_mode_is_reported_only_when_a_job_without_a_guard_uses_it() {
    let reported_under = |condition: &str| -> Vec<String> {
        workflow_findings(
            &include_str!(
                "fixtures/workflow-cache-mode-with-one-job-under-a-condition-workflow.yml"
            )
            .replace("CONDITION", condition),
            "cache-write-untrusted",
        )
        .into_iter()
        .map(|finding| finding.text)
        .collect()
    };
    similar_asserts::assert_eq!(actual: reported_under("always()"), expected: ["write"]);
    similar_asserts::assert_eq!(
        actual: reported_under("github.event_name == 'push'"),
        expected: Vec::<String>::new()
    );
}

#[test]
fn action_manifest_rules_report_manifest_parts() {
    let manifest = indoc! {r#"
        name: n
        descriptio: d
        authr: a
        runs:
          using: node20
          main: index.js
        inputs:
          token:
            description: t
            deprecationMessage: ''
          1st:
            description: x
        outputs:
          'out put':
            description: o
        branding:
          icon: rocket
          color: blue
    "#};
    let collect = |rule| {
        manifest_findings(manifest, rule)
            .into_iter()
            .map(|finding| (finding.code, finding.text))
            .collect::<Vec<_>>()
    };
    let owned = |code: &str, text: &str| vec![(code.to_owned(), text.to_owned())];
    similar_asserts::assert_eq!(
        actual: collect("action-branding"),
        expected: owned("unknown-branding-icon", "rocket")
    );
    similar_asserts::assert_eq!(
        actual: collect("action-input-deprecation"),
        expected: owned("empty-deprecation-message", "''")
    );
    similar_asserts::assert_eq!(
        actual: collect("action-input-id"),
        expected: owned("invalid-action-input-id", "1st")
    );
    similar_asserts::assert_eq!(
        actual: collect("action-output-id"),
        expected: owned("invalid-action-output-id", "'out put'")
    );
    similar_asserts::assert_eq!(
        actual: collect("action-runtime"),
        expected: owned("runtime-replaced-by-node24", "node20")
    );
    similar_asserts::assert_eq!(
        actual: collect("misspelled-action-metadata-key"),
        expected: vec![
            (
                "key-one-edit-from-documented-key".to_owned(),
                "descriptio".to_owned()
            ),
            (
                "key-one-edit-from-documented-key".to_owned(),
                "authr".to_owned()
            ),
        ]
    );
    let runtime = manifest_findings(manifest, "action-runtime");
    similar_asserts::assert_eq!(
        actual: runtime[0].message,
        expected: "runs.using \"node20\" is no longer a runner runtime, and the runner runs the action with node24"
    );
    similar_asserts::assert_eq!(actual: runtime[0].help.as_deref(), expected: Some("set runs.using to node24"));
    let misspelled = manifest_findings(manifest, "misspelled-action-metadata-key");
    similar_asserts::assert_eq!(
        actual: misspelled[0].message,
        expected: "key \"descriptio\" is one edit away from \"description\", which the manifest lacks, and GitHub Actions ignores \"descriptio\""
    );
    similar_asserts::assert_eq!(
        actual: misspelled[0].help.as_deref(),
        expected: Some("rename it to \"description\"")
    );
}

#[test]
fn composite_action_output_value_ports_go_composite_output_requires_value() {
    let cases: [(&str, &str, Option<&str>); 9] = [
        (
            "{probe: {description: test}}",
            "{using: composite, steps: []}",
            Some("probe"),
        ),
        (
            concat!("\n", "  probe: {}\n",),
            "{using: composite, steps: []}",
            Some("probe"),
        ),
        (
            "{probe: {description: test, value: ok}}",
            "{using: composite, steps: []}",
            None,
        ),
        // Go accepts "VALUE", and the runner looks up properties by ordinal comparison.
        //
        // - [`MappingDefinition.cs`, line 72][ordinal-properties]
        //
        // [ordinal-properties]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/Schema/MappingDefinition.cs#L72
        (
            "{probe: {VALUE: ok}}",
            "{using: composite, steps: []}",
            Some("probe"),
        ),
        (
            "{probe: {value: {a: b}}}",
            "{using: composite, steps: []}",
            None,
        ),
        ("{probe: test}", "{using: composite, steps: []}", None),
        ("{}", "{using: composite, steps: []}", None),
        (
            "{probe: {description: test}}",
            "{using: node24, main: main.js}",
            None,
        ),
        (
            "{probe: {description: test}}",
            "{using: docker, image: docker://alpine}",
            None,
        ),
    ];
    for (outputs, runs, expected) in cases {
        let manifest = formatdoc!(
            r#"
                name: Probe
                description: Audit
                outputs: {outputs}
                runs: {runs}
            "#
        );
        let findings = manifest_findings(&manifest, "composite-action-output-value");
        let found = findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>();
        let wanted = expected
            .map(|text| ("composite-output-without-value", text))
            .into_iter()
            .collect::<Vec<_>>();
        similar_asserts::assert_eq!(actual: found, expected: wanted, "{outputs} {runs}");
    }
    let findings = manifest_findings(
        indoc! {r#"
            name: Probe
            description: Audit
            outputs: {probe: {description: test}}
            runs: {using: composite, steps: []}
        "#},
        "composite-action-output-value",
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "composite action output \"probe\" lacks a \"value\" key, and the runner leaves the output empty"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("add a \"value\" key with the expression that produces it")
    );
}

#[test]
fn action_manifest_rules_accept_current_manifests() {
    let manifest = indoc! {r#"
        name: n
        description: d
        author: a
        extension-key: x
        runs:
          using: node24
          main: index.js
        inputs:
          token:
            description: t
            deprecationMessage: use the app token
        outputs:
          result:
            description: r
        branding:
          icon: Git-Branch
          color: blue
    "#};
    for rule in [
        "action-branding",
        "action-input-deprecation",
        "action-input-id",
        "action-output-id",
        "action-runtime",
        "misspelled-action-metadata-key",
    ] {
        similar_asserts::assert_eq!(actual: manifest_findings(manifest, rule), expected: [], "{rule}");
    }
}

#[test]
fn an_input_key_one_edit_from_a_documented_input_key_is_reported() {
    let found = manifest_findings(
        indoc! {r#"
            name: Example
            description: Example action
            inputs:
              token:
                descripton: Token
              other:
                description: Other
                descripton: Other
            runs:
              using: composite
              steps: []
        "#},
        "misspelled-action-metadata-key",
    );
    let wordings: Vec<(&str, &str, &str, Option<&str>)> = found
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [(
            "key-one-edit-from-documented-key",
            "descripton",
            "key \"descripton\" of input \"token\" is one edit away from \"description\", which the input lacks, and GitHub Actions ignores \"descripton\"",
            Some("rename it to \"description\""),
        )]
    );
}

#[test]
fn an_extra_key_is_reported_once_either_as_misspelled_or_as_extra() {
    let manifest = indoc! {r#"
        name: Example
        description: Example action
        autor: Octo
        links: https://example.com
        inputs:
          token:
            descripton: Token
            type: string
        runs:
          using: composite
          steps: []
    "#};
    similar_asserts::assert_eq!(
        actual: [
            texts(&manifest_findings(manifest, "misspelled-action-metadata-key")),
            texts(&manifest_findings(manifest, "syntax-check")),
        ]
        .concat(),
        expected: [
            ("action.yml", "key-one-edit-from-documented-key", "autor"),
            ("action.yml", "key-one-edit-from-documented-key", "descripton"),
            ("action.yml", "extra-key", "links"),
            ("action.yml", "extra-key", "type"),
        ]
    );
}

fn manifest_with_branding_icon(icon: &str) -> String {
    formatdoc! {r#"
        name: n
        description: d
        runs:
          using: node24
          main: index.js
        branding:
          icon: {icon}
          color: blue
    "#}
}

#[test]
fn an_unknown_branding_icon_with_one_close_icon_is_renamed_to_it() {
    similar_asserts::assert_eq!(
        actual: applied_manifest_fixes(&manifest_with_branding_icon("gitbranch"), "action-branding"),
        expected: [applied_fix(
            "Rename \"gitbranch\" to \"git-branch\"",
            FixApplicability::NeedsReview,
            &manifest_with_branding_icon("git-branch"),
            &[],
        )]
    );
}

/// GitHub run 49587897731 ran a step that uses an action with `branding.color: pink`.
#[test]
fn an_unknown_branding_color_is_a_warning_that_the_marketplace_shows_no_color() {
    let input = indoc! {r#"
        name: n
        description: d
        runs:
          using: node24
          main: index.js
        branding:
          icon: activity
          color: pink
    "#};
    let findings = manifest_findings(input, "action-branding");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("action.yml", "unknown-branding-color", "pink")]
    );
    similar_asserts::assert_eq!(
        actual: (findings[0].message.as_str(), findings[0].help.as_deref()),
        expected: (
            "branding color \"pink\" is not a color of GitHub Marketplace, so the Marketplace shows no color",
            Some("the colors are \"white\", \"black\", \"yellow\", \"blue\", \"green\", \"orange\", \"red\", \"purple\", \"gray-dark\""),
        )
    );
    similar_asserts::assert_eq!(actual: texts(&manifest_findings(input, "syntax-check")), expected: []);
}

#[test]
fn an_unknown_branding_icon_between_two_equally_close_icons_gets_no_rename() {
    let input = manifest_with_branding_icon("look");
    let findings = manifest_findings(&input, "action-branding");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("action.yml", "unknown-branding-icon", "look")]
    );
    similar_asserts::assert_eq!(
        actual: (findings[0].message.as_str(), findings[0].help.as_deref()),
        expected: (
            "branding icon \"look\" is not an icon of GitHub Marketplace, so the Marketplace shows no icon",
            Some("see https://docs.github.com/en/actions/reference/workflows-and-actions/metadata-syntax#brandingicon"),
        )
    );
    similar_asserts::assert_eq!(actual: applied_manifest_fixes(&input, "action-branding"), expected: []);
}
