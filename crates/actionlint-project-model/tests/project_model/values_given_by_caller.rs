use actionlint_diagnostic::Location;
use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, CallChainOutcome, DocumentId, DocumentRole,
    EvaluationPoint, Project, ProjectBuilder, UsesResolution, UsesSiteId,
    ValuesThatDecideConditions, files_behind_call, outcome_of_a_finding_behind_a_call,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::model::{DocumentKind, UsesReference};
use indoc::{formatdoc, indoc};

use crate::file_on_github;

struct CalledFile<'text> {
    uses: &'text str,
    kind: DocumentKind,
    text: &'text str,
}

struct CallingProject {
    project: Project,
    called: Vec<DocumentId>,
    call: UsesSiteId,
}

impl CallingProject {
    fn new(workflow: &str, files: &[CalledFile<'_>]) -> Self {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                ".github/workflows/ci.yml",
                workflow,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let call = builder.uses_sites()[0].id;
        let called: Vec<DocumentId> = files
            .iter()
            .map(|file| {
                let (called, git_ref) = file.uses.split_once('@').unwrap();
                let (location, role) = match file.kind {
                    DocumentKind::Workflow => {
                        let (repository, name) = called.split_once("/.github/").unwrap();
                        (
                            file_on_github(repository, &format!(".github/{name}"), git_ref),
                            DocumentRole::ReusableWorkflowReferencedByUses,
                        )
                    }
                    DocumentKind::ActionManifest => (
                        file_on_github(called, "action.yml", git_ref),
                        DocumentRole::ActionReferencedByUses,
                    ),
                };
                builder
                    .add_remote_document(&location, file.text, file.kind, role)
                    .unwrap()
            })
            .collect();
        for (file, document) in files.iter().zip(&called) {
            let resolution = match file.kind {
                DocumentKind::Workflow => UsesResolution::ReusableWorkflow(*document),
                DocumentKind::ActionManifest => UsesResolution::Action(
                    builder
                        .add_action(Action {
                            identity: ActionIdentity::DirectoryInProject {
                                path: file.uses.to_owned(),
                            },
                            declaration: ActionDeclaration::ManifestFile {
                                manifest: *document,
                            },
                        })
                        .unwrap(),
                ),
            };
            let sites: Vec<UsesSiteId> = builder
                .uses_sites()
                .into_iter()
                .filter(|site| site.specification.text.value == file.uses)
                .map(|site| site.id)
                .collect();
            for site in sites {
                builder.resolve_uses(site, resolution).unwrap();
            }
        }
        Self {
            project: builder.build(),
            called,
            call,
        }
    }

    fn outcome_at(&self, text: &str, deciding: ValuesThatDecideConditions) -> CallChainOutcome {
        let site = self.project.uses_site(self.call).unwrap();
        let call = Location {
            source: site.location.document.source(),
            span: site.specification.occurrence_span(),
        };
        let (origin, start) = self
            .called
            .iter()
            .find_map(|document| {
                let source = self.project.document(*document).unwrap().source();
                source.text().find(text).map(|start| (*document, start))
            })
            .unwrap();
        let finding = Location {
            source: origin.source(),
            span: Span::new(
                ByteOffset::from_usize(start).unwrap(),
                ByteOffset::from_usize(start + text.len()).unwrap(),
            )
            .unwrap(),
        };
        outcome_of_a_finding_behind_a_call(
            &self.project,
            call,
            origin,
            finding,
            EvaluationPoint::StepRun,
            deciding,
        )
        .unwrap()
    }
}

const RUNS: CallChainOutcome = CallChainOutcome::EveryCallInTheChainRuns;
const SKIPPED: CallChainOutcome = CallChainOutcome::CallSkippedByConstantCondition;
const UNKNOWN: CallChainOutcome = CallChainOutcome::CallDependsOnConditionDecidedAtRuntime;

/// The runner evaluates the `with` of a step before the defaults of the manifest, as
/// `ActionRunner.cs` shows, and gives a composite action every input as a string.
#[test]
fn the_inputs_of_a_step_decide_the_conditions_of_the_composite_action_it_calls() {
    let outcome = |with: &str, condition: &str| {
        CallingProject::new(
            &formatdoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: macos-latest
                    steps:
                      - uses: octo/setup@v1
                        with: {with}
            "#},
            &[CalledFile {
                uses: "octo/setup@v1",
                kind: DocumentKind::ActionManifest,
                text: &formatdoc! {r#"
                    name: Setup
                    description: d
                    inputs:
                      cache:
                        default: true
                      token:
                        default: ${{{{ github.token }}}}
                      path:
                        description: no default
                      version:
                        default: 1.20
                      delay:
                        default: 0.00001
                    runs:
                      using: composite
                      steps:
                        - if: {condition}
                          run: echo
                          shell: bash
                "#},
            }],
        )
        .outcome_at("echo", ValuesThatDecideConditions::RunnerAndInputsOfTheCall)
    };
    for (with, condition, expected) in [
        ("{}", "inputs.cache == 'true'", RUNS),
        ("{}", "inputs.cache == true", SKIPPED),
        ("{ Cache: false }", "inputs.cache == 'true'", SKIPPED),
        ("{ cache: false }", "inputs.cache", RUNS),
        ("{ cache: '' }", "inputs.cache", SKIPPED),
        (
            "{ cache: \"${{ runner.os == 'macOS' }}\" }",
            "inputs.cache == 'true'",
            RUNS,
        ),
        (
            "{ cache: \"${{ github.ref }}\" }",
            "inputs.cache == 'true'",
            UNKNOWN,
        ),
        (
            "{ cache: \"a ${{ github.ref }}\" }",
            "inputs.cache == 'true'",
            UNKNOWN,
        ),
        (
            "{ \"${{ insert }}\": \"${{ fromJSON(vars.INPUTS) }}\" }",
            "inputs.cache == 'true'",
            UNKNOWN,
        ),
        ("{}", "inputs.token", UNKNOWN),
        ("{}", "inputs.path", SKIPPED),
        ("{ path: here }", "inputs.path", RUNS),
        ("{ undeclared: x }", "inputs.undeclared == 'y'", UNKNOWN),
        ("{ path: 3.10 }", "inputs.path == '3.1'", RUNS),
        ("{ path: 3.10 }", "inputs.path == '3.10'", SKIPPED),
        ("{ path: '3.10' }", "inputs.path == '3.10'", RUNS),
        ("{ path: 0x1F }", "inputs.path == '31'", RUNS),
        ("{ path: 1e15 }", "inputs.path == '1e15'", UNKNOWN),
        ("{}", "inputs.version == '1.2'", RUNS),
        ("{}", "inputs.version == '1.20'", SKIPPED),
        ("{}", "inputs.delay == '0.00001'", UNKNOWN),
        ("{}", "runner.os == 'macOS'", RUNS),
        ("{}", "runner.os == 'Linux'", SKIPPED),
        ("{}", "github.ref && runner.os == 'Linux'", SKIPPED),
        ("{}", "github.ref || runner.os == 'Linux'", UNKNOWN),
    ] {
        similar_asserts::assert_eq!(
            actual: outcome(with, condition),
            expected: expected,
            "with: {with}, if: {condition}"
        );
    }
}

#[test]
fn the_inputs_of_a_job_decide_the_conditions_of_the_workflow_it_calls_by_their_types() {
    let outcome = |with: &str, condition: &str| {
        CallingProject::new(
            &formatdoc! {r#"
                on: push
                jobs:
                  call:
                    uses: octo/flows/.github/workflows/build.yml@v1
                    with: {with}
            "#},
            &[CalledFile {
                uses: "octo/flows/.github/workflows/build.yml@v1",
                kind: DocumentKind::Workflow,
                text: &formatdoc! {r#"
                    on:
                      workflow_call:
                        inputs:
                          publish:
                            type: boolean
                          retries:
                            type: number
                            default: 3
                          channel:
                            type: string
                    jobs:
                      build:
                        if: {condition}
                        runs-on: windows-latest
                        steps:
                          - if: runner.os == 'Windows'
                            run: echo
                "#},
            }],
        )
        .outcome_at("echo", ValuesThatDecideConditions::RunnerAndInputsOfTheCall)
    };
    for (with, condition, expected) in [
        ("{}", "inputs.publish", SKIPPED),
        ("{ publish: true }", "inputs.publish", RUNS),
        (
            "{ publish: \"${{ github.ref == 'x' }}\" }",
            "inputs.publish",
            UNKNOWN,
        ),
        ("{ publish: 'true' }", "inputs.publish", UNKNOWN),
        ("{}", "inputs.retries > 2", RUNS),
        ("{ retries: 1 }", "inputs.retries > 2", SKIPPED),
        ("{}", "inputs.channel", SKIPPED),
        ("{ channel: stable }", "inputs.channel == 'stable'", RUNS),
        ("{ channel: null }", "inputs.channel", SKIPPED),
        ("{ channel: \"${{ null }}\" }", "inputs.channel", SKIPPED),
        ("{ channel: true }", "inputs.channel == 'true'", RUNS),
        ("{ channel: false }", "inputs.channel", RUNS),
        (
            "{ channel: \"${{ false }}\" }",
            "inputs.channel == 'false'",
            RUNS,
        ),
        ("{ channel: 1.20 }", "inputs.channel == '1.2'", RUNS),
        ("{ channel: 1.20 }", "inputs.channel == '1.20'", SKIPPED),
        ("{ channel: 1e15 }", "inputs.channel == '1e15'", UNKNOWN),
        ("{ channel: \"${{ 7 }}\" }", "inputs.channel == '7'", RUNS),
        ("{ publish: null }", "inputs.publish", UNKNOWN),
    ] {
        similar_asserts::assert_eq!(
            actual: outcome(with, condition),
            expected: expected,
            "with: {with}, if: {condition}"
        );
    }
}

#[test]
fn a_job_of_the_called_workflow_that_needs_a_job_is_skipped_with_it_for_the_inputs_of_the_call() {
    let outcome = |publish: &str| {
        CallingProject::new(
            &formatdoc! {r#"
                on: push
                jobs:
                  call:
                    uses: octo/flows/.github/workflows/build.yml@v1
                    with: {{ publish: {publish} }}
            "#},
            &[CalledFile {
                uses: "octo/flows/.github/workflows/build.yml@v1",
                kind: DocumentKind::Workflow,
                text: include_str!(
                    "fixtures/called-workflow-with-a-job-after-an-optional-job-workflow.yml"
                ),
            }],
        )
        .outcome_at("echo", ValuesThatDecideConditions::RunnerAndInputsOfTheCall)
    };
    similar_asserts::assert_eq!(
        actual: [
            outcome("false"),
            outcome("true"),
            outcome("\"${{ github.ref_type == 'tag' }}\""),
        ],
        expected: [SKIPPED, RUNS, UNKNOWN]
    );
}

const OUTER_ACTION: &str = indoc! {r#"
    name: Outer
    description: d
    inputs:
      mode:
        default: quick
    runs:
      using: composite
      steps:
        - uses: octo/inner@v1
          with:
            level: ${{ inputs.mode }}
"#};

const INNER_ACTION: &str = indoc! {r#"
    name: Inner
    description: d
    inputs:
      level:
        required: true
    runs:
      using: composite
      steps:
        - if: inputs.level == 'full'
          run: echo
          shell: bash
        - if: inputs.level == 'quick'
          uses: octo/quick@v1
        - if: inputs.level == 'full'
          uses: octo/full@v1
        - if: github.ref
          uses: octo/sometimes@v1
"#};

fn project_calling_an_action_that_passes_its_input_on(with: &str) -> CallingProject {
    CallingProject::new(
        &formatdoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/outer@v1
                    with: {with}
        "#},
        &[
            CalledFile {
                uses: "octo/outer@v1",
                kind: DocumentKind::ActionManifest,
                text: OUTER_ACTION,
            },
            CalledFile {
                uses: "octo/inner@v1",
                kind: DocumentKind::ActionManifest,
                text: INNER_ACTION,
            },
        ],
    )
}

#[test]
fn an_input_reaches_the_condition_of_an_action_inside_the_action() {
    let outcome = |with, deciding| {
        project_calling_an_action_that_passes_its_input_on(with).outcome_at("echo", deciding)
    };
    similar_asserts::assert_eq!(
        actual: [
            outcome("{ mode: full }", ValuesThatDecideConditions::RunnerAndInputsOfTheCall),
            outcome("{ mode: full }", ValuesThatDecideConditions::RunnerOfTheCall),
            outcome("{}", ValuesThatDecideConditions::RunnerAndInputsOfTheCall),
        ],
        expected: [RUNS, UNKNOWN, SKIPPED]
    );
}

#[test]
fn a_runner_decides_a_condition_unless_constants_decide_alone() {
    let outcome = |deciding| {
        CallingProject::new(
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: octo/setup@v1
            "#},
            &[CalledFile {
                uses: "octo/setup@v1",
                kind: DocumentKind::ActionManifest,
                text: indoc! {r#"
                    name: Setup
                    description: d
                    runs:
                      using: composite
                      steps:
                        - if: runner.os == 'Windows'
                          run: echo
                          shell: bash
                "#},
            }],
        )
        .outcome_at("echo", deciding)
    };
    similar_asserts::assert_eq!(
        actual: [
            outcome(ValuesThatDecideConditions::RunnerOfTheCall),
            outcome(ValuesThatDecideConditions::ConstantsAlone),
        ],
        expected: [SKIPPED, UNKNOWN]
    );
}

#[test]
fn the_calls_inside_called_files_carry_the_outcome_of_their_own_chain() {
    let calling = project_calling_an_action_that_passes_its_input_on("{}");
    let calls = |continues_into: fn(&str) -> bool| -> Vec<(String, CallChainOutcome)> {
        files_behind_call(&calling.project, calling.call, &|site| {
            matches!(
                &site.specification.reference,
                UsesReference::Repository(repository) if continues_into(&repository.repository)
            )
        })
        .into_iter()
        .flat_map(|file| file.calls)
        .map(|call| (call.site.specification.text.value.clone(), call.outcome))
        .collect()
    };
    let call = |uses: &str, outcome| (uses.to_owned(), outcome);
    similar_asserts::assert_eq!(
        actual: [calls(|_| false), calls(|repository| repository == "inner")],
        expected: [
            vec![call("octo/inner@v1", RUNS)],
            vec![
                call("octo/inner@v1", RUNS),
                call("octo/quick@v1", RUNS),
                call("octo/full@v1", SKIPPED),
                call("octo/sometimes@v1", UNKNOWN),
            ],
        ]
    );
}

#[test]
fn an_action_that_calls_itself_with_a_longer_input_each_time_is_read_once() {
    let calling = CallingProject::new(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/loop@v1
                    with: { text: x }
        "#},
        &[CalledFile {
            uses: "octo/loop@v1",
            kind: DocumentKind::ActionManifest,
            text: indoc! {r#"
                name: Loop
                description: d
                inputs:
                  text:
                    description: d
                runs:
                  using: composite
                  steps:
                    - uses: octo/loop@v1
                      with:
                        text: ${{ format('{0}x', inputs.text) }}
                    - run: echo
                      shell: bash
            "#},
        }],
    );
    similar_asserts::assert_eq!(
        actual: (
            files_behind_call(&calling.project, calling.call, &|_| true).len(),
            calling.outcome_at("echo", ValuesThatDecideConditions::RunnerAndInputsOfTheCall),
        ),
        expected: (1, RUNS)
    );
}

/// Each action calls the next one with twenty different inputs, so the chains of calls behind the
/// first number twenty to the power of nine.
#[test]
fn a_file_that_many_chains_of_calls_reach_is_read_a_limited_number_of_times() {
    const FILES: usize = 10;
    let uses: Vec<String> = (0..FILES)
        .map(|number| format!("octo/number-{number}@v1"))
        .collect();
    let texts: Vec<String> = (1..=FILES)
        .map(|next| {
            let calls: String = (0..20)
                .map(|suffix| match uses.get(next) {
                    Some(next) => format!(
                        "    - {{ uses: {next}, with: {{ text: \"${{{{ format('{{0}} {suffix}', inputs.text) }}}}\" }} }}\n"
                    ),
                    None => format!("    - {{ run: echo {suffix}, shell: bash }}\n"),
                })
                .collect();
            formatdoc! {r#"
                name: Many calls
                description: d
                inputs:
                  text:
                    description: d
                runs:
                  using: composite
                  steps:
                {calls}"#}
        })
        .collect();
    let files: Vec<CalledFile<'_>> = uses
        .iter()
        .zip(&texts)
        .map(|(uses, text)| CalledFile {
            uses,
            kind: DocumentKind::ActionManifest,
            text,
        })
        .collect();
    let calling = CallingProject::new(
        indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: octo/number-0@v1
                    with: { text: x }
        "#},
        &files,
    );
    let readings = files_behind_call(&calling.project, calling.call, &|_| true);
    let last_file = calling.called[FILES - 1];
    similar_asserts::assert_eq!(
        actual: readings
            .iter()
            .filter(|file| file.document == last_file)
            .count(),
        expected: 65
    );
}

#[test]
fn an_input_that_grows_past_the_longest_computed_text_is_unknown() {
    let outcome = |repetitions: usize| {
        let format = "{0}".repeat(repetitions);
        CallingProject::new(
            &formatdoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: octo/setup@v1
                        with:
                          text: ${{{{ format('{format}', '0123456789') }}}}
            "#},
            &[CalledFile {
                uses: "octo/setup@v1",
                kind: DocumentKind::ActionManifest,
                text: indoc! {r#"
                    name: Setup
                    description: d
                    inputs:
                      text:
                        description: d
                    runs:
                      using: composite
                      steps:
                        - if: inputs.text
                          run: echo
                          shell: bash
                "#},
            }],
        )
        .outcome_at("echo", ValuesThatDecideConditions::RunnerAndInputsOfTheCall)
    };
    similar_asserts::assert_eq!(actual: [outcome(2_100), outcome(2_101)], expected: [RUNS, UNKNOWN]);
}
