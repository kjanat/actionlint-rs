use std::path::Path;
use std::sync::OnceLock;

use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::Severity;
use actionlint_linter::external::ExternalRuleRun;
use actionlint_linter::external::PluginCallFailure;
use actionlint_linter::external::PluginFailureCause;
use actionlint_linter::interface::RuleDefaultState;
use actionlint_plugin::CompiledComponentStorage;
use actionlint_plugin::PluginComponent;
use actionlint_plugin::PluginHost;
use actionlint_plugin::PluginLimits;
use actionlint_plugin::run_plugin;
use actionlint_semantic::Action;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::ActionIdentity;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::StepReference;
use actionlint_semantic::UsesCaller;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::shells::CustomShells;
use actionlint_test_plugins::rshellcheck_plugin_component;
use actionlint_workflow::model::DocumentKind;
use indoc::formatdoc;
use indoc::indoc;

mod errexit_status;

const RULE: &str = "rshellcheck";

const NO_OPTIONS: &str = "{}";

fn shared_host() -> &'static PluginHost {
    static HOST: OnceLock<PluginHost> = OnceLock::new();
    HOST.get_or_init(|| {
        PluginHost::new(
            PluginLimits::default(),
            CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
                directory: Path::new(env!("CARGO_TARGET_TMPDIR")).join("rshellcheck-compiled-code"),
            },
        )
        .unwrap()
    })
}

fn run_with_options(options: &str, project: &Project) -> ExternalRuleRun {
    let host = shared_host();
    let plugin = host
        .load(PluginComponent {
            display_name: rshellcheck_plugin_component().file_name(),
            bytes: &rshellcheck_plugin_component().bytes(),
        })
        .unwrap()
        .with_options(options.to_owned());
    run_plugin(host, &plugin, project, &CustomShells::default())
}

struct ProjectFixture {
    builder: ProjectBuilder,
}

impl ProjectFixture {
    fn new() -> Self {
        Self {
            builder: ProjectBuilder::new(),
        }
    }

    fn workflow(&mut self, name: &str, text: &str) -> DocumentId {
        self.builder
            .add_document(
                name,
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap()
    }

    fn manifest(&mut self, name: &str, text: &str) -> DocumentId {
        self.builder
            .add_document(
                name,
                text,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap()
    }

    fn caller_step(&self, document: DocumentId, uses: &str) -> StepReference {
        let steps: Vec<StepReference> = self
            .builder
            .uses_sites()
            .into_iter()
            .filter(|site| {
                site.location.document == document && site.specification.text.value == uses
            })
            .filter_map(|site| match site.caller {
                UsesCaller::Step(step) => Some(step),
                UsesCaller::Job { .. } => None,
            })
            .collect();
        let [step] = steps.as_slice() else {
            panic!("{steps:?}");
        };
        *step
    }

    fn manifest_with_caller(&mut self, name: &str, text: &str, caller: StepReference) {
        let manifest = self.manifest(name, text);
        let action = self
            .builder
            .add_action(Action {
                identity: ActionIdentity::DirectoryInProject {
                    path: name.trim_end_matches("/action.yml").to_owned(),
                },
                declaration: ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let site = self
            .builder
            .uses_sites()
            .into_iter()
            .find(|site| site.caller == UsesCaller::Step(caller))
            .map(|site| site.id)
            .unwrap();
        self.builder
            .resolve_uses(site, UsesResolution::Action(action))
            .unwrap();
    }

    fn build(self) -> Project {
        self.builder.build()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    document: String,
    code: String,
    severity: Severity,
    text: String,
    message: String,
    help: Option<String>,
}

fn rule_findings_with_options(rule: &str, options: &str, project: &Project) -> Vec<Finding> {
    let run = run_with_options(options, project);
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    run.diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            Finding {
                document: source.name().to_owned(),
                code: diagnostic.code().to_string(),
                severity: diagnostic.severity(),
                text: source.slice(diagnostic.origin().span).unwrap().to_owned(),
                message: diagnostic.message().to_owned(),
                help: diagnostic.help().map(str::to_owned),
            }
        })
        .collect()
}

fn findings_with_options(options: &str, project: &Project) -> Vec<Finding> {
    rule_findings_with_options(RULE, options, project)
}

fn rule_findings(rule: &str, project: &Project) -> Vec<Finding> {
    rule_findings_with_options(rule, NO_OPTIONS, project)
}

fn findings(project: &Project) -> Vec<Finding> {
    rule_findings(RULE, project)
}

fn rule_workflow_findings(rule: &str, text: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    rule_findings(rule, &fixture.build())
}

fn workflow_findings(text: &str) -> Vec<Finding> {
    rule_workflow_findings(RULE, text)
}

fn manifest_findings(text: &str) -> Vec<Finding> {
    let mut fixture = ProjectFixture::new();
    fixture.manifest("action.yml", text);
    findings(&fixture.build())
}

fn texts(findings: &[Finding]) -> Vec<(&str, &str, &str)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.document.as_str(),
                finding.code.as_str(),
                finding.text.as_str(),
            )
        })
        .collect()
}

type OwnedFindingTexts = Vec<(String, String, String)>;

fn owned_texts(findings: &[Finding]) -> OwnedFindingTexts {
    texts(findings)
        .into_iter()
        .map(|(document, code, text)| (document.to_owned(), code.to_owned(), text.to_owned()))
        .collect()
}

fn codes_texts_and_messages(findings: &[Finding]) -> Vec<(&str, &str, &str)> {
    findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
            )
        })
        .collect()
}

fn unused_assignments(findings: &[Finding]) -> Vec<&str> {
    findings
        .iter()
        .filter(|finding| finding.code == "SC2034")
        .map(|finding| finding.text.as_str())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SkippedNote {
    explanation: String,
    document: String,
    location_texts: Vec<String>,
}

fn note(explanation: &str, document: &str, location_texts: &[&str]) -> SkippedNote {
    SkippedNote {
        explanation: explanation.to_owned(),
        document: document.to_owned(),
        location_texts: location_texts
            .iter()
            .map(|text| (*text).to_owned())
            .collect(),
    }
}

fn skipped_notes_for_rule(project: &Project, rule: &str) -> Vec<SkippedNote> {
    let run = run_with_options(NO_OPTIONS, project);
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let completeness = run.unevaluated_places.into_iter().fold(
        Completeness::complete(),
        Completeness::with_unevaluated_place,
    );
    completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Unevaluated {
                rules,
                reason,
                locations,
            } if rules.iter().any(|skipping| skipping.as_str() == rule) => Some(SkippedNote {
                explanation: reason.explanation.to_owned(),
                document: reason.document.to_owned(),
                location_texts: locations
                    .iter()
                    .map(|location| {
                        project
                            .source(location.source)
                            .unwrap()
                            .slice(location.span)
                            .unwrap()
                            .to_owned()
                    })
                    .collect(),
            }),
            IncompletenessNote::Reason { .. } | IncompletenessNote::Unevaluated { .. } => None,
        })
        .collect()
}

fn explanations_and_rules_of_unevaluated_places(project: &Project) -> Vec<(String, Vec<String>)> {
    let run = run_with_options(NO_OPTIONS, project);
    similar_asserts::assert_eq!(actual: run.failures, expected: []);
    let completeness = run.unevaluated_places.into_iter().fold(
        Completeness::complete(),
        Completeness::with_unevaluated_place,
    );
    completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::Unevaluated { rules, reason, .. } => Some((
                reason.explanation.to_owned(),
                rules.iter().map(|rule| rule.as_str().to_owned()).collect(),
            )),
            IncompletenessNote::Reason { .. } => None,
        })
        .collect()
}

fn job_with_steps(steps: &str) -> String {
    formatdoc!(
        r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
        {steps}"#
    )
}

fn step_findings(step: &str) -> Vec<Finding> {
    let indented: String = step.lines().map(|line| format!("      {line}\n")).collect();
    workflow_findings(&job_with_steps(&indented))
}

const UNQUOTED_VARIABLE: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo $GREETING
"#};

#[test]
fn errexit_status_needs_configuration_and_shellcheck_runs_by_default() {
    let plugin = shared_host()
        .load(PluginComponent {
            display_name: rshellcheck_plugin_component().file_name(),
            bytes: &rshellcheck_plugin_component().bytes(),
        })
        .unwrap();
    similar_asserts::assert_eq!(
        actual: plugin
            .declarations()
            .iter()
            .map(|declaration| (declaration.id().to_string(), declaration.default_state()))
            .collect::<Vec<_>>(),
        expected: [
            ("rshellcheck", RuleDefaultState::EnabledByDefault),
            (
                "rshellcheck:errexit-status",
                RuleDefaultState::DisabledByDefault
            ),
        ]
        .map(|(rule, state)| (rule.to_owned(), state))
    );
}

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &job_with_steps("      - run: echo $1\n"));
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo $1
                  shell: bash
        "#},
    );
    let findings = findings(&fixture.build());
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "SC2086", "$1"),
            ("action.yml", "SC2086", "$1"),
        ]
    );
    let expected = "Double quote to prevent globbing and word splitting.";
    similar_asserts::assert_eq!(actual: findings[0].message, expected: expected);
    similar_asserts::assert_eq!(actual: findings[1].message, expected: expected);
}

#[test]
fn findings_in_a_literal_block_map_to_their_source_line() {
    let findings = workflow_findings(&job_with_steps(concat!(
        "      - run: |\n",
        "          echo ok\n",
        "          echo $1\n",
    )));
    similar_asserts::assert_eq!(actual: texts(&findings), expected: [("workflow.yml", "SC2086", "$1")]);
}

#[test]
fn findings_in_a_folded_block_map_across_folded_line_breaks() {
    let findings = workflow_findings(&job_with_steps(concat!(
        "      - run: >\n",
        "          echo\n",
        "          ok $1\n",
    )));
    similar_asserts::assert_eq!(actual: texts(&findings), expected: [("workflow.yml", "SC2086", "$1")]);
}

#[test]
fn findings_in_a_double_quoted_scalar_map_across_escape_sequences() {
    let findings = workflow_findings(&job_with_steps(
        "      - run: \"true\\n\\techo \\u00e9 $1\"\n",
    ));
    similar_asserts::assert_eq!(actual: texts(&findings), expected: [("workflow.yml", "SC2086", "$1")]);
}

#[test]
fn aliased_script_findings_land_on_anchor_text() {
    let findings = workflow_findings(&job_with_steps(concat!(
        "      - run: &script echo $1\n",
        "      - run: *script\n",
        "      - run: [echo, $1]\n",
    )));
    similar_asserts::assert_eq!(actual: texts(&findings), expected: [("workflow.yml", "SC2086", "$1")]);
}

#[test]
fn template_script_findings_map_to_source_in_every_scalar_style() {
    let cases = [
        (
            "literal block",
            indoc! {r#"
                - run: |
                    echo ${{ github.sha }}
                    ok $1
            "#},
        ),
        (
            "folded block",
            indoc! {r#"
                - run: >
                    echo ${{ github.sha }}
                    ok $1
            "#},
        ),
        (
            "double-quoted scalar",
            indoc! {r#"
                - run: "echo \"${{ github.ref }}\"\t$1"
            "#},
        ),
        (
            "single-quoted scalar",
            indoc! {r#"
                - run: 'echo ''${{ github.ref }}'' $1'
            "#},
        ),
        (
            "folded block with a known template value",
            indoc! {r#"
                - run: >
                    echo
                    ${{ github.event_name == 'push' && '$HOME' || 'x' }}
            "#},
        ),
        (
            "double-quoted scalar with a known template value",
            indoc! {r#"
                - run: "echo ${{ github.event_name == 'push' && '$HOME' || 'x' }}"
            "#},
        ),
        (
            "matrix value",
            indoc! {r#"
                - run: |
                    echo "${{ matrix.x }}"
                    echo $1
            "#},
        ),
    ];
    let actual: Vec<(&str, Vec<(String, String)>)> = cases
        .iter()
        .map(|(case, step)| {
            let messages_and_texts = step_findings(step)
                .into_iter()
                .map(|finding| (finding.message, finding.text))
                .collect();
            (*case, messages_and_texts)
        })
        .collect();
    let quote = || "Double quote to prevent globbing and word splitting.".to_owned();
    let quote_when_push = || {
        "Double quote to prevent globbing and word splitting. \
         (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")"
            .to_owned()
    };
    let known_template = || "${{ github.event_name == 'push' && '$HOME' || 'x' }}".to_owned();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("literal block", vec![(quote(), "$1".to_owned())]),
            ("folded block", vec![(quote(), "$1".to_owned())]),
            (
                "double-quoted scalar",
                vec![
                    (
                        "Quote repeated spaces to avoid them collapsing into one.".to_owned(),
                        r#"echo \"${{ github.ref }}\"\t$1"#.to_owned(),
                    ),
                    (quote(), "$1".to_owned()),
                ],
            ),
            ("single-quoted scalar", vec![(quote(), "$1".to_owned())]),
            (
                "folded block with a known template value",
                vec![(quote_when_push(), known_template())],
            ),
            (
                "double-quoted scalar with a known template value",
                vec![(quote_when_push(), known_template())],
            ),
            ("matrix value", vec![(quote(), "$1".to_owned())]),
        ]
    );
}

#[test]
fn parser_diagnostic_points_to_the_unclosed_quote_in_yaml() {
    let workflow = job_with_steps("      - run: |\n          echo first\n          echo don't\n");
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &workflow);
    let run = run_with_options(NO_OPTIONS, &fixture.build());
    let quote = workflow.find('\'').unwrap();
    let span = run
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "SC1073")
        .unwrap()
        .origin()
        .span;
    similar_asserts::assert_eq!(actual: span.start().to_usize()..span.end().to_usize(), expected: quote..quote);
}

#[test]
fn each_finding_carries_shellcheck_code_and_severity() {
    let findings = workflow_findings(&job_with_steps(concat!(
        "      - run: '[ -z \"$x\"]'\n",
        "      - run: cd dir\n",
        "        shell: bash {0}\n",
        "      - run: echo $1\n",
        "      - run: x=`date`\n",
    )));
    let codes_texts_and_severities: Vec<(&str, &str, Severity)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.severity,
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: codes_texts_and_severities,
        expected: [
            ("SC1073", "", Severity::Error),
            ("SC1019", "", Severity::Error),
            ("SC2154", "$x", Severity::Warning),
            ("SC1020", "", Severity::Error),
            ("SC1072", "", Severity::Error),
            ("SC2164", "cd dir", Severity::Warning),
            ("SC2086", "$1", Severity::Information),
            ("SC2034", "x", Severity::Warning),
            ("SC2006", "`date`", Severity::Information),
        ]
    );
}

#[test]
fn effective_shell_chooses_dialect_or_skips_script() {
    let steps = [
        concat!("      - run: '[[ -n $x ]]'\n", "        shell: sh\n",),
        concat!(
            "      - run: '[[ -n $x ]]'\n",
            "        shell: bash -e {0}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: bash -e\n",),
        concat!("      - run: echo $1\n", "        shell: pwsh\n",),
        concat!(
            "      - run: echo $1\n",
            "        shell: ${{ inputs.shell }}\n",
        ),
        concat!("      - run: echo $1\n", "        shell: SH\n",),
    ]
    .concat();
    let findings = workflow_findings(&job_with_steps(&steps));
    let codes: Vec<&str> = findings
        .iter()
        .map(|finding| finding.code.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: codes, expected: ["SC3010"]);
}

#[test]
fn runner_defaults_check_linux_and_macos_and_skip_windows_and_unknown_runners() {
    let runners = [
        "ubuntu-latest",
        "macos-latest",
        "windows-latest",
        "${{ matrix.os }}",
    ];
    let actual: Vec<(&str, OwnedFindingTexts)> = runners
        .iter()
        .map(|runs_on| {
            let findings = workflow_findings(&formatdoc!(
                r#"
                    on: push
                    jobs:
                      test:
                        runs-on: {runs_on}
                        steps:
                          - run: echo $1
                "#
            ));
            (*runs_on, owned_texts(&findings))
        })
        .collect();
    let positional_parameter = || {
        vec![(
            "workflow.yml".to_owned(),
            "SC2086".to_owned(),
            "$1".to_owned(),
        )]
    };
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("ubuntu-latest", positional_parameter()),
            ("macos-latest", positional_parameter()),
            ("windows-latest", Vec::new()),
            ("${{ matrix.os }}", Vec::new()),
        ]
    );
    let defaults = workflow_findings(indoc! {r#"
        on: push
        defaults:
          run:
            shell: ${{ inputs.shell }}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo $1
    "#});
    similar_asserts::assert_eq!(actual: defaults, expected: []);
}

#[test]
fn job_default_shell_chooses_script_dialect() {
    let findings = workflow_findings(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            defaults:
              run:
                shell: sh
            steps:
              - run: "[[ -n x ]]"
    "#});
    similar_asserts::assert_eq!(
        actual: codes_texts_and_messages(&findings),
        expected: vec![
            ("SC3010", "[[ -n x ]]", "In POSIX sh, [[ ]] is undefined."),
            ("SC2157", "x", "Argument to -n is always true due to literal strings."),
        ]
    );
}

#[test]
fn unevaluated_scripts_get_one_note_per_file_and_shell() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              unix:
                runs-on: ubuntu-latest
                steps:
                  - run: echo $1
                    shell: pwsh
                  - run: echo $2
                    shell: pwsh
                  - run: echo $1
                    shell: perl {0}
                  - run: echo $1
                    shell: bash -c {0}
                  - run: echo $1
                    shell: bash ${{ inputs.flags }} {0}
                  - run: echo $1
                    shell: sh -o pipefail {0}
                  - run: echo $1
                    shell: ${{ inputs.shell }}
                  - run: echo $1
                    shell: bash -euo -pipefail {0}
              windows:
                runs-on: windows-latest
                steps:
                  - run: echo $1
                  - run: echo $1
                    shell: bash -o 'pipefail' {0}
              unknown:
                runs-on: ${{ inputs.runner }}
                steps:
                  - run: echo $1
              computed-defaults:
                runs-on: ubuntu-latest
                defaults:
                  run: ${{ fromJSON(inputs.defaults) }}
                steps:
                  - run: echo $1
              computed-container:
                runs-on: ubuntu-latest
                container: ${{ inputs.image }}
                steps:
                  - run: echo $1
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
                - run: echo $1
                  shell: python
                - run: echo $1
        "#},
    );
    similar_asserts::assert_eq!(
        actual: skipped_notes_for_rule(&fixture.build(), RULE),
        expected: vec![
            note(
                "cannot check the run scripts under shell \"bash -c {0}\", where the step passes the script path as the command string",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: bash -c {0}"#}],
            ),
            note(
                "cannot check the run scripts under shell \"sh -o pipefail {0}\", whose options lie outside the known options of that shell",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: sh -o pipefail {0}"#}],
            ),
            note(
                "cannot check the run scripts under shell \"bash -o 'pipefail' {0}\" outside Linux and macOS runners, where the program decides the meaning of single quotes",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo $1
                            shell: bash -o 'pipefail' {0}"#}],
            ),
        ]
    );
}

#[test]
fn misspellings_depend_on_the_names_available_to_the_script() {
    for (environment, expected) in [
        ("{VERSION: one}", true),
        ("${{ fromJSON(vars.ENVIRONMENT) }}", false),
    ] {
        let findings = step_findings(&format!("- run: echo \"$VERSOIN\"\n  env: {environment}"));
        let actual = texts(&findings);
        similar_asserts::assert_eq!(
            actual: actual.iter().any(|(_, code, _)| *code == "SC2154"),
            expected: expected,
            "{actual:?}"
        );
    }
}

#[test]
fn incomplete_environment_preserves_unrelated_diagnostics() {
    let findings = manifest_findings(indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
            - run: |
                source ./env.sh
                echo "$UNDEFINED_ELSEWHERE"
                if [ "a" = "b" ]; then echo; fi
                for x in 1; do echo "$x"; done
              shell: bash
    "#});
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("action.yml", "SC1091", "./env.sh"),
            ("action.yml", "SC2050", "="),
            ("action.yml", "SC2043", "1")
        ]
    );
}

#[test]
fn failing_cd_ends_script_under_runner_default_arguments() {
    let findings = workflow_findings(include_str!("testdata/errexit_by_shell.yaml"));
    let reported: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.code == "SC2164")
        .map(|finding| finding.text.as_str())
        .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
            "cd custom_bash_without_errexit",
            "cd custom_bash_with_pipefail_only",
            "cd custom_sh_without_errexit",
        ]
    );
}

#[test]
fn failing_cd_in_composite_action_ends_script_under_selected_shell() {
    let findings = manifest_findings(indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
            - run: cd bash_step
              shell: bash
            - run: cd sh_step
              shell: sh
            - run: cd bare_step
              shell: bash {0}
    "#});
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("action.yml", "SC2164", "cd bare_step")]
    );
}

#[test]
fn rule_skips_shells_with_unusable_arguments() {
    let shells = [
        "bash -c {0}",
        "bash --bogus {0}",
        "sh --posix {0}",
        "bash -o ${{ inputs.option }} {0}",
        "bash -u {0}",
    ];
    let actual: Vec<(&str, OwnedFindingTexts)> = shells
        .iter()
        .map(|shell| {
            let step = formatdoc! {r#"
                - run: echo $1
                  shell: {shell}
            "#};
            (*shell, owned_texts(&step_findings(&step)))
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("bash -c {0}", Vec::new()),
            ("bash --bogus {0}", Vec::new()),
            ("sh --posix {0}", Vec::new()),
            ("bash -o ${{ inputs.option }} {0}", Vec::new()),
            (
                "bash -u {0}",
                vec![(
                    "workflow.yml".to_owned(),
                    "SC2086".to_owned(),
                    "$1".to_owned(),
                )],
            ),
        ]
    );
}

#[test]
fn only_unix_runners_trust_single_quotes_after_script_path() {
    let runners = [
        "ubuntu-latest",
        "macos-latest",
        "windows-latest",
        "${{ matrix.os }}",
    ];
    let actual: Vec<(&str, OwnedFindingTexts)> = runners
        .iter()
        .map(|runs_on| {
            let findings = workflow_findings(&formatdoc!(
                r#"
                    on: push
                    jobs:
                      test:
                        runs-on: {runs_on}
                        steps:
                          - run: echo $1
                            shell: bash -e {{0}} 'x y'
                "#
            ));
            (*runs_on, owned_texts(&findings))
        })
        .collect();
    let positional_parameter = || {
        vec![(
            "workflow.yml".to_owned(),
            "SC2086".to_owned(),
            "$1".to_owned(),
        )]
    };
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            ("ubuntu-latest", positional_parameter()),
            ("macos-latest", positional_parameter()),
            ("windows-latest", Vec::new()),
            ("${{ matrix.os }}", Vec::new()),
        ]
    );
}

#[test]
fn environment_export_marks_assignments_used() {
    let job = |runs_on: &str, shell: &str| {
        formatdoc!(
            r#"
                on: push
                env:
                  workflow_name: w
                jobs:
                  test:
                    runs-on: {runs_on}
                    env:
                      JOB_NAME: j
                    steps:
                      - run: |
                          workflow_name=1
                          JOB_NAME=2
                          STEP_NAME=3
                          GITHUB_SHA=4
                          RUNNER_OS=5
                          undeclared=6
                {shell}        env:
                          STEP_NAME: s
            "#
        )
    };
    let unused = |text: &str| -> Vec<String> {
        unused_assignments(&workflow_findings(text))
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    similar_asserts::assert_eq!(actual: unused(&job("ubuntu-latest", "")), expected: ["undeclared"]);
    similar_asserts::assert_eq!(actual: unused(&job("macos-latest", "")), expected: ["undeclared"]);
    let on_windows = unused(&job("windows-latest", "        shell: bash\n"));
    similar_asserts::assert_eq!(
        actual: on_windows,
        expected: [
            "workflow_name",
            "JOB_NAME",
            "STEP_NAME",
            "GITHUB_SHA",
            "RUNNER_OS",
            "undeclared"
        ]
    );
    similar_asserts::assert_eq!(
        actual: unused(&job("${{ matrix.os }}", "        shell: bash\n")),
        expected: on_windows
    );
}

#[test]
fn composite_steps_export_caller_environment_and_runtime_names_on_unix_runners() {
    let mut fixture = ProjectFixture::new();
    let workflow = fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  CALLER_NAME: c
                steps:
                  - uses: ./local
                  - run: GITHUB_ACTION_PATH=1
        "#},
    );
    let caller = fixture.caller_step(workflow, "./local");
    fixture.manifest_with_caller(
        "local/action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: |
                    GITHUB_ACTION_PATH=1
                    CALLER_NAME=2
                    STEP_ONLY=3
                    other=4
                  shell: bash
                  env:
                    STEP_ONLY: x
        "#},
        caller,
    );
    let findings = findings(&fixture.build());
    let unused_per_document: Vec<(&str, Vec<String>)> = ["local/action.yml", "workflow.yml"]
        .into_iter()
        .map(|document| {
            let of_document: Vec<Finding> = findings
                .iter()
                .filter(|finding| finding.document == document)
                .cloned()
                .collect();
            let unused: Vec<String> = unused_assignments(&of_document)
                .into_iter()
                .map(str::to_owned)
                .collect();
            (document, unused)
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: unused_per_document,
        expected: vec![
            ("local/action.yml", vec!["other".to_owned()]),
            ("workflow.yml", vec!["GITHUB_ACTION_PATH".to_owned()]),
        ]
    );
}

#[test]
fn a_composite_action_without_a_known_caller_exports_no_names() {
    let findings = manifest_findings(indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
            - run: |
                GITHUB_ACTION_PATH=1
                CALLER_NAME=2
                STEP_ONLY=3
                other=4
              shell: bash
              env:
                STEP_ONLY: x
    "#});
    similar_asserts::assert_eq!(
        actual: unused_assignments(&findings),
        expected: ["GITHUB_ACTION_PATH", "CALLER_NAME", "STEP_ONLY", "other"]
    );
}

#[test]
fn literal_environment_reports_unknown_shell_variables() {
    let findings = workflow_findings(indoc! {r#"
        on: push
        env:
          A: a
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              B: b
            steps:
              - run: echo "$A $B $C $c"
                env:
                  D: d
    "#});
    similar_asserts::assert_eq!(actual: texts(&findings), expected: [("workflow.yml","SC2154","$C"),("workflow.yml","SC2154","$c")]);
}

#[test]
fn computed_and_inserted_environment_names_export_nothing_extra() {
    let findings = workflow_findings(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            env: ${{ fromJSON(inputs.env) }}
            steps:
              - run: |
                  known=1
                env:
                  ${{ inputs.name }}: x
                  ${{ insert }}:
                    NAMED: y
    "#});
    similar_asserts::assert_eq!(actual: unused_assignments(&findings), expected: ["known"]);
}

#[test]
fn rule_checks_known_template_values_and_findings_name_value() {
    let findings = workflow_findings(include_str!("testdata/known_template_value.yaml"));
    similar_asserts::assert_eq!(
        actual: codes_texts_and_messages(&findings),
        expected: vec![
            (
                "SC2086",
                "${{ github.event_name == 'push' && '$HOME' || 'x' }}",
                "Double quote to prevent globbing and word splitting. (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")",
            ),
            (
                "SC1010",
                "",
                "Use semicolon or linefeed before 'done' (or quote to make it literal).",
            ),
        ]
    );
}

#[test]
fn findings_name_only_templates_on_their_rows() {
    let findings = workflow_findings(&job_with_steps(concat!(
        "      - run: |\n",
        "          cat ${{ inputs.glob && '*.txt' || '' }} x\n",
        "          echo ${{ github.event_name == 'push' && '$HOME' || 'x' }} $1\n",
    )));
    let codes_and_messages: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.message.as_str()))
        .collect();
    similar_asserts::assert_eq!(
        actual: codes_and_messages,
        expected: [
            (
                "SC2035",
                "Use ./*glob* or -- *glob* so names with dashes won't become options. (when ${{ inputs.glob && '*.txt' || '' }} is \"*.txt\")",
            ),
            (
                "SC2086",
                "Double quote to prevent globbing and word splitting. (when ${{ github.event_name == 'push' && '$HOME' || 'x' }} is \"$HOME\")",
            ),
            ("SC2086", "Double quote to prevent globbing and word splitting."),
        ]
    );
}

#[test]
fn findings_quote_unusual_alternative_characters_by_code_point() {
    let findings = workflow_findings(&job_with_steps(&format!(
        "      - run: echo ${{{{ inputs.a && '$A{}\"x\\y' || 'y' }}}}\n",
        '\u{200B}'
    )));
    let messages: Vec<&str> = findings
        .iter()
        .filter(|finding| finding.code == "SC1073")
        .map(|finding| finding.message.as_str())
        .collect();
    similar_asserts::assert_eq!(
        actual: messages,
        expected: vec![
            "Couldn't parse this double quoted string. Fix to allow more checks. \
             (when ${{ inputs.a && '$AU+200B\"x\\y' || 'y' }} is \"$AU+200B\\\"x\\\\y\")",
        ]
    );
}

fn jobs_of_workflow_each_alone(workflow: &str) -> Vec<(String, String)> {
    let (head, jobs) = workflow.split_once("jobs:\n").unwrap();
    let mut each_alone: Vec<(String, String)> = Vec::new();
    for line in jobs.lines() {
        let job_name = line
            .strip_prefix("  ")
            .filter(|rest| !rest.starts_with(' ') && !rest.starts_with('#'))
            .and_then(|rest| rest.strip_suffix(':'));
        match (job_name, each_alone.last_mut()) {
            (Some(name), _) => {
                let mut text = format!("{head}jobs:\n");
                text.push_str(line);
                text.push('\n');
                each_alone.push((name.to_owned(), text));
            }
            (None, Some((_, text))) if line.starts_with(' ') || line.is_empty() => {
                text.push_str(line);
                text.push('\n');
            }
            (None, _) => {}
        }
    }
    each_alone
}

#[test]
fn default_shell_detection_matches_go_fixture() {
    let actual: Vec<(String, OwnedFindingTexts)> =
        jobs_of_workflow_each_alone(include_str!("testdata/default_shell_detection.yaml"))
            .into_iter()
            .map(|(job, workflow)| (job, owned_texts(&workflow_findings(&workflow))))
            .collect();
    let checked = || {
        vec![
            (
                "workflow.yml".to_owned(),
                "SC2154".to_owned(),
                "$Env".to_owned(),
            ),
            (
                "workflow.yml".to_owned(),
                "SC2086".to_owned(),
                "$Env".to_owned(),
            ),
            (
                "workflow.yml".to_owned(),
                "SC2283".to_owned(),
                "=".to_owned(),
            ),
        ]
    };
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            "job-level",
            "step-level",
            "step-level-2",
            "step-level-1",
            "custom-bash",
            "custom-sh",
        ]
        .into_iter()
        .map(|job| (job.to_owned(), checked()))
        .collect::<Vec<_>>()
    );
}

#[test]
fn rule_skips_other_shells_in_go_fixtures() {
    let fixtures = [
        (
            "job_default_shell_pwsh.yaml",
            include_str!("testdata/job_default_shell_pwsh.yaml"),
        ),
        (
            "workflow_default_shell_pwsh.yaml",
            include_str!("testdata/workflow_default_shell_pwsh.yaml"),
        ),
        (
            "windows_runner_default_shell.yaml",
            include_str!("testdata/windows_runner_default_shell.yaml"),
        ),
    ];
    let actual: Vec<(&str, Vec<Finding>)> = fixtures
        .iter()
        .map(|(name, text)| (*name, workflow_findings(text)))
        .collect();
    let expected: Vec<(&str, Vec<Finding>)> = fixtures
        .iter()
        .map(|(name, _)| (*name, Vec::new()))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn positions_match_go_integration_fixture() {
    let findings = workflow_findings(include_str!("testdata/shellcheck_integration.yaml"));
    let quote = "Double quote to prevent globbing and word splitting.";
    similar_asserts::assert_eq!(
        actual: codes_texts_and_messages(&findings),
        expected: vec![
            ("SC2154","$FOO","FOO is referenced but not assigned."),
            ("SC2086", "$FOO", quote),
            ("SC2154","$FOO","FOO is referenced but not assigned."),
            ("SC2086", "$FOO", quote),
            ("SC2086", "$FOO", quote),
            ("SC2154","$FOO","FOO is referenced but not assigned."),
            ("SC2086", "$FOO", quote),
            ("SC2154","$FOO","FOO is referenced but not assigned."),
            ("SC2086", "$FOO", quote),
            (
                "SC2291",
                "echo \"x\"\t$FOO",
                "Quote repeated spaces to avoid them collapsing into one.",
            ),
            ("SC2154","$FOO","FOO is referenced but not assigned."),
            ("SC2086", "$FOO", quote),
        ]
    );
}

#[test]
fn a_job_container_runs_a_script_without_a_shell_through_sh() {
    let containers = [
        ("container: node:22", "    container: node:22\n"),
        ("no container", ""),
        ("container: ''", "    container: ''\n"),
        (
            "container: ${{ inputs.image }}",
            "    container: ${{ inputs.image }}\n",
        ),
    ];
    let actual: Vec<(&str, Vec<String>)> = containers
        .iter()
        .map(|(case, container)| {
            let messages = workflow_findings(&formatdoc!(
                r#"
                    on: push
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                    {container}    steps:
                          - run: "[[ -n x ]] && echo x"
                "#
            ))
            .into_iter()
            .filter(|finding| finding.code == "SC3010")
            .map(|finding| finding.message)
            .collect();
            (*case, messages)
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: vec![
            (
                "container: node:22",
                vec!["In POSIX sh, [[ ]] is undefined.".to_owned()],
            ),
            ("no container", Vec::new()),
            ("container: ''", Vec::new()),
            ("container: ${{ inputs.image }}", Vec::new()),
        ]
    );
}

#[test]
fn an_excluded_code_and_a_raised_minimum_severity_are_silent() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", UNQUOTED_VARIABLE);
    let project = fixture.build();
    let codes = |options: &str| -> Vec<String> {
        findings_with_options(options, &project)
            .into_iter()
            .map(|finding| finding.code)
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: [
            codes(NO_OPTIONS),
            codes(r#"{"exclude":["SC2086"]}"#),
            codes(r#"{"severity":"warning"}"#),
        ],
        expected: [vec!["SC2154".to_owned(),"SC2086".to_owned()], vec!["SC2154".to_owned()], vec!["SC2154".to_owned()]]
    );
}

#[test]
fn invalid_option_fails_plugin_call_with_its_message() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", UNQUOTED_VARIABLE);
    let run = run_with_options(r#"{"shell":"bash"}"#, &fixture.build());
    similar_asserts::assert_eq!(actual: run.diagnostics, expected: []);
    let causes: Vec<&PluginFailureCause> =
        run.failures.iter().map(|failure| &failure.cause).collect();
    similar_asserts::assert_eq!(
        actual: causes,
        expected: [&PluginFailureCause::Call(PluginCallFailure::ReturnedError {
            message: r#"rshellcheck has no option "shell". Its options are "exclude" and "severity""#
                .to_owned()
        })]
    );
}

#[test]
fn skipped_script_note_lists_every_skipping_rule() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "text"
                    shell: bash -c {0}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: explanations_and_rules_of_unevaluated_places(&fixture.build()),
        expected: vec![(
            "cannot check the run scripts under shell \"bash -c {0}\", where the step passes the script path as the command string"
                .to_owned(),
            vec!["rshellcheck".to_owned(), "rshellcheck:errexit-status".to_owned()],
        )]
    );
}
