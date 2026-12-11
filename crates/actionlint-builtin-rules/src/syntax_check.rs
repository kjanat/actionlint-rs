use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_project_model::{DocumentOrigin, ProjectDocument};
use actionlint_rule_api::{
    DocumentFile, GithubProbeMeasurement, GithubRunEffect, ProposedEdit, ProposedFix, Reporter,
    Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_template_tree::{TemplateProblem, TemplateProblemKind};
use actionlint_workflow_lowering::{
    AdditionalYamlDocuments, DialectViolation, DocumentKind, ExpectedShape, ExpressionUsage,
    FoundShape, GithubAcceptance, InsertedCollection, LoweringProblem, LoweringProblemKind,
    ValueDomain,
};
use actionlint_workflow_model::{TRIGGER_EVENT_NAMES, TriggerEventName, UnknownUsesReason};
use actionlint_yaml_syntax::{CoreSchemaScalarKind, ScalarStyle};

use crate::github_probe_runs;
use crate::mapping_position_names::mapping_position_name;
use crate::permissions::is_permissions_problem;
use crate::source_text_edits::{
    close_spelling_rename, close_spelling_rename_of_unknown_key, editable_source_text,
    report_with_fix_when_available, verbatim_scalar_replacement,
};
use crate::yaml_syntax_codes;
use crate::yaml_syntax_problem_wording::{
    yaml_syntax_problem_is_reported, yaml_syntax_problem_wording,
};

pub struct SyntaxCheck;

const fn rejected_by_github(name: &'static str, evidence: RunEffectEvidence) -> RuleCode {
    RuleCode::new(
        name,
        Severity::Error,
        GithubRunEffect::RunFailsAtLoadOrStartup(evidence),
    )
}

const fn measured_on_github(measurements: &'static [GithubProbeMeasurement]) -> RunEffectEvidence {
    RunEffectEvidence::MeasuredOnGithub { measurements }
}

const fn actions_runner_source(file: &'static str, line: u32) -> RunEffectEvidence {
    crate::pinned_sources::actions_runner_line(file, line)
}

const WORKFLOW_YAML_READER: &str = "src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs";
const ACTION_MANIFEST_YAML_READER: &str =
    "src/Sdk/DTPipelines/Pipelines/ObjectTemplating/YamlObjectReader.cs";

pub const UNKNOWN_KEY: RuleCode = rejected_by_github(
    "unknown-key",
    measured_on_github(&[
        github_probe_runs::UNKNOWN_KEY_AT_WORKFLOW_ROOT_PROBE,
        github_probe_runs::STEP_KEY_IN_UPPER_CASE_PROBE,
    ]),
);
pub const IGNORED_UNKNOWN_KEY: RuleCode = RuleCode::new(
    "ignored-unknown-key",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
)
.reporting_text_without_effect();
pub const MISSING_REQUIRED_KEY: RuleCode = rejected_by_github(
    "missing-required-key",
    measured_on_github(&[github_probe_runs::SCHEDULE_ENTRY_WITHOUT_CRON_PROBE]),
);
pub const MISSING_ONE_OF_KEYS: RuleCode = rejected_by_github(
    "missing-one-of-keys",
    measured_on_github(&[github_probe_runs::STEP_WITHOUT_RUN_OR_USES_PROBE]),
);
pub const AMBIGUOUS_STEP_KIND: RuleCode = rejected_by_github(
    "ambiguous-step-kind",
    measured_on_github(&[github_probe_runs::STEP_WITH_RUN_AND_USES_PROBE]),
);
pub const WRONG_VALUE_SHAPE: RuleCode = rejected_by_github(
    "wrong-value-shape",
    measured_on_github(&[
        github_probe_runs::SCHEDULE_WITH_NULL_VALUE_PROBE,
        github_probe_runs::ALIAS_TO_SCALAR_WHERE_MAPPING_IS_EXPECTED_PROBE,
        github_probe_runs::STRING_AS_EVENT_CONFIGURATION_PROBE,
    ]),
);
pub const EMPTY_STRING: RuleCode = rejected_by_github(
    "empty-string",
    measured_on_github(&[github_probe_runs::JOB_CONTAINER_WITH_EMPTY_IMAGE_PROBE]),
);
pub const EXPRESSION_NOT_ALLOWED: RuleCode = rejected_by_github(
    "expression-not-allowed",
    measured_on_github(&[
        github_probe_runs::EXPRESSION_IN_BACKGROUND_PROBE,
        github_probe_runs::EXPRESSION_AS_DEFAULTS_PROBE,
        github_probe_runs::EXPRESSION_AS_EVENT_CONFIGURATION_PROBE,
        github_probe_runs::EXPRESSION_AS_JOB_OUTPUTS_PROBE,
        github_probe_runs::EXPRESSION_AS_JOB_PROBE,
        github_probe_runs::EXPRESSION_AS_SCHEDULE_ENTRY_PROBE,
        github_probe_runs::EXPRESSION_AS_STEP_PROBE,
        github_probe_runs::EXPRESSION_AS_WORKFLOW_DISPATCH_INPUT_PROBE,
        github_probe_runs::INSERT_A_NEW_KEY_UNDER_CALL_WITH_PROBE,
        github_probe_runs::INSERT_REPEATING_A_LITERAL_KEY_UNDER_CALL_WITH_PROBE,
        github_probe_runs::INSERT_EXPRESSION_UNDER_CALL_WITH_PROBE,
    ]),
);
pub const DUPLICATE_KEY: RuleCode = rejected_by_github(
    "duplicate-key",
    measured_on_github(&[github_probe_runs::EVENT_NAME_TWICE_IGNORING_CASE_PROBE]),
);
pub const DISALLOWED_VALUE: RuleCode = rejected_by_github(
    "disallowed-value",
    measured_on_github(&[
        github_probe_runs::JOB_PERMISSIONS_WRITE_STRING_PROBE,
        github_probe_runs::JOB_PERMISSIONS_NULL_PROBE,
    ]),
);
pub const INVALID_USES_REFERENCE: RuleCode = rejected_by_github(
    "invalid-uses-reference",
    measured_on_github(&[
        github_probe_runs::STEP_USES_BUILTIN_NAME_PROBE,
        github_probe_runs::JOB_USES_BUILTIN_NAME_PROBE,
    ]),
);
pub const INVALID_CONTAINER_IMAGE: RuleCode = RuleCode::new(
    "invalid-container-image",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached(actions_runner_source(
        "src/Runner.Worker/ActionManager.cs",
        1479,
    )),
);
/// GitHub runs a local action whose `runs.image` is `alpine:3`.
///
/// - `runs.image: alpine:3`: the workflow ran ([probe file][invalid-container-image],
///   [run][invalid-container-image-run])
///
/// [invalid-container-image]: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-invalid-container-image.yml
/// [invalid-container-image-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48170481954
pub const CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX: RuleCode = RuleCode::new(
    "container-image-without-docker-prefix",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
);
/// GitHub rejects a workflow file that holds no YAML document.
///
/// - zero bytes: GitHub rejected the workflow file at load ([probe file][empty],
///   [run][empty-run])
/// - only a comment: GitHub rejected the workflow file at load ([probe file][comment],
///   [run][comment-run])
///
/// [empty]: https://github.com/kjanat/action-ref-lab/blob/e6065cc0fbe5970a8e3eaabfb47751f73484fe7e/.github/workflows/probe-empty-workflow-file.yml
/// [empty-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48389530051
/// [comment]: https://github.com/kjanat/action-ref-lab/blob/e6065cc0fbe5970a8e3eaabfb47751f73484fe7e/.github/workflows/probe-workflow-file-with-only-a-comment.yml
/// [comment-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48389526706
pub const NO_YAML_DOCUMENT: RuleCode = rejected_by_github(
    "no-yaml-document",
    measured_on_github(&[
        github_probe_runs::EMPTY_WORKFLOW_FILE_PROBE,
        github_probe_runs::WORKFLOW_FILE_WITH_ONLY_A_COMMENT_PROBE,
    ]),
);
pub const NO_YAML_DOCUMENT_IN_ACTION_MANIFEST: RuleCode = RuleCode::new(
    "no-yaml-document-in-action-manifest",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached(measured_on_github(&[
        github_probe_runs::EMPTY_ACTION_MANIFEST_PROBE,
    ])),
);
pub const ADDITIONAL_YAML_DOCUMENT: RuleCode = rejected_by_github(
    "additional-yaml-document",
    actions_runner_source(ACTION_MANIFEST_YAML_READER, 172),
);
pub const IGNORED_YAML_DOCUMENT: RuleCode = RuleCode::new(
    "ignored-yaml-document",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
)
.reporting_text_without_effect();
pub const UNKNOWN_EVENT: RuleCode = rejected_by_github(
    "unknown-event",
    measured_on_github(&[
        github_probe_runs::UNKNOWN_EVENT_NAME_PROBE,
        github_probe_runs::UNKNOWN_EVENT_NAME_AS_STRING_PROBE,
        github_probe_runs::UNKNOWN_EVENT_NAME_IN_SEQUENCE_PROBE,
    ]),
);
pub const FILE_DIALECT_VIOLATION: RuleCode = rejected_by_github(
    "file-dialect-violation",
    actions_runner_source(ACTION_MANIFEST_YAML_READER, 227),
);
pub const INVALID_TEMPLATE: RuleCode = rejected_by_github(
    "invalid-template",
    measured_on_github(&[github_probe_runs::RECURSIVE_ALIAS_PROBE]),
);
pub const TEMPLATE_LIMIT_EXCEEDED: RuleCode = rejected_by_github(
    "template-limit-exceeded",
    actions_runner_source(
        "src/Sdk/WorkflowParser/ObjectTemplating/TemplateMemory.cs",
        371,
    ),
);
pub const TEMPLATE_LIMIT_EXCEEDED_IN_ACTION_MANIFEST: RuleCode = RuleCode::new(
    "template-limit-exceeded-in-action-manifest",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached(measured_on_github(&[
        github_probe_runs::ACTION_MANIFEST_NESTED_101_LEVELS_PROBE,
        github_probe_runs::UNKNOWN_KEY_NESTED_101_LEVELS_PROBE,
    ])),
);
/// GitHub loads a workflow whose `${{ insert }}` repeats a key of the mapping it inserts into, and
/// fails the run at startup when it expands the insert:
/// [`TemplateEvaluator.cs`, line 191][evaluator].
///
/// - `strategy.matrix` inserts `os` next to `os`: the run failed at startup
///   ([probe file][matrix-repeat], [run][matrix-repeat-run])
/// - `strategy.matrix` inserts `arch` next to `os`: the workflow ran
///   ([probe file][matrix-new-axis], [run][matrix-new-axis-run])
/// - `strategy` inserts `fail-fast` next to `fail-fast`: the run failed at startup
///   ([probe file][strategy-repeat], [run][strategy-repeat-run])
/// - `strategy` inserts `max-parallel` next to `fail-fast`: the workflow ran
///   ([probe file][strategy-new-key], [run][strategy-new-key-run])
///
/// [evaluator]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateEvaluator.cs#L191
/// [matrix-repeat]: https://github.com/kjanat/action-ref-lab/blob/b6b5ad2ec5a3bcf9afb2426f7f8531035c0daf18/.github/workflows/probe-matrix-insert-repeating-an-axis.yml
/// [matrix-repeat-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48331007202
/// [matrix-new-axis]: https://github.com/kjanat/action-ref-lab/blob/b6b5ad2ec5a3bcf9afb2426f7f8531035c0daf18/.github/workflows/probe-matrix-insert-a-new-axis.yml
/// [matrix-new-axis-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48331007198
/// [strategy-repeat]: https://github.com/kjanat/action-ref-lab/blob/b6b5ad2ec5a3bcf9afb2426f7f8531035c0daf18/.github/workflows/probe-strategy-insert-repeating-fail-fast.yml
/// [strategy-repeat-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48331007052
/// [strategy-new-key]: https://github.com/kjanat/action-ref-lab/blob/b6b5ad2ec5a3bcf9afb2426f7f8531035c0daf18/.github/workflows/probe-strategy-insert-max-parallel.yml
/// [strategy-new-key-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48331006818
pub const INSERTED_KEY_REPEATS_A_KEY: RuleCode = rejected_by_github(
    "inserted-key-repeats-a-key",
    measured_on_github(&[
        github_probe_runs::MATRIX_INSERT_REPEATING_AN_AXIS_PROBE,
        github_probe_runs::STRATEGY_INSERT_REPEATING_FAIL_FAST_PROBE,
    ]),
);
/// GitHub rejects a workflow file with a mapping or sequence under `${{ insert }}` in a mapping of
/// strings.
///
/// - step `env`: GitHub rejected the workflow file at load ([probe file][step-env],
///   [run][step-env-run])
/// - job `env`: GitHub rejected the workflow file at load ([probe file][job-env],
///   [run][job-env-run])
/// - workflow `env`: GitHub rejected the workflow file at load ([probe file][workflow-env],
///   [run][workflow-env-run])
/// - step `with`: GitHub rejected the workflow file at load ([probe file][step-with],
///   [run][step-with-run])
/// - job container `env`: GitHub rejected the workflow file at load
///   ([probe file][container-env], [run][container-env-run])
/// - service `env`: GitHub rejected the workflow file at load ([probe file][service-env],
///   [run][service-env-run])
/// - a sequence in step `env`: GitHub rejected the workflow file at load
///   ([probe file][sequence-step-env], [run][sequence-step-env-run])
///
/// [step-env]: https://github.com/kjanat/action-ref-lab/blob/15a9a9b36bf4a0525314e9b156f311df71a30b1e/.github/workflows/probe-insert-mapping-in-workflow-step-env.yml
/// [step-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326963030
/// [job-env]: https://github.com/kjanat/action-ref-lab/blob/15a9a9b36bf4a0525314e9b156f311df71a30b1e/.github/workflows/probe-insert-mapping-in-job-env.yml
/// [job-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326959648
/// [workflow-env]: https://github.com/kjanat/action-ref-lab/blob/57635faa340be0d1f903895a4a53c89cd7aa8d61/.github/workflows/probe-insert-mapping-in-workflow-env.yml
/// [workflow-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48333671664
/// [step-with]: https://github.com/kjanat/action-ref-lab/blob/57635faa340be0d1f903895a4a53c89cd7aa8d61/.github/workflows/probe-insert-mapping-in-workflow-step-with.yml
/// [step-with-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48333668132
/// [container-env]: https://github.com/kjanat/action-ref-lab/blob/96171f1a5f5d2fa14e7fecf3cff5f4df3b239948/.github/workflows/probe-insert-mapping-in-job-container-env.yml
/// [container-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48330744547
/// [service-env]: https://github.com/kjanat/action-ref-lab/blob/96171f1a5f5d2fa14e7fecf3cff5f4df3b239948/.github/workflows/probe-insert-mapping-in-service-env.yml
/// [service-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48330748685
/// [sequence-step-env]: https://github.com/kjanat/action-ref-lab/blob/c095d0e67b02c9fb8c04b7364e041e3280f82c10/.github/workflows/probe-insert-sequence-in-workflow-step-env.yml
/// [sequence-step-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48334683746
pub const INSERTED_COLLECTION_NOT_EXPECTED: RuleCode = rejected_by_github(
    "inserted-collection-not-expected",
    measured_on_github(&[
        github_probe_runs::INSERT_MAPPING_IN_WORKFLOW_STEP_ENV_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_JOB_ENV_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_WORKFLOW_ENV_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_WORKFLOW_STEP_WITH_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_JOB_CONTAINER_ENV_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_SERVICE_ENV_PROBE,
        github_probe_runs::INSERT_SEQUENCE_IN_WORKFLOW_STEP_ENV_PROBE,
    ]),
);
/// The runner fails the step that uses an action manifest with a mapping or sequence under
/// `${{ insert }}` in a mapping of strings.
///
/// - composite step `with`: the step failed, and GitHub said "A mapping was not expected"
///   ([probe file][step-with], [run][step-with-run])
/// - composite step `env`: the step failed, and GitHub said "A mapping was not expected"
///   ([probe file][step-env], [run][step-env-run])
/// - Docker container action `runs.env`: the step failed, and GitHub said "A mapping was not
///   expected" ([probe file][runs-env], [run][runs-env-run])
/// - a sequence in composite step `env`: the step failed, and GitHub said "A sequence was not
///   expected" ([probe file][sequence-step-env], [run][sequence-step-env-run])
///
/// [step-with]: https://github.com/kjanat/action-ref-lab/blob/15a9a9b36bf4a0525314e9b156f311df71a30b1e/.github/workflows/probe-insert-mapping-in-action-step-with.yml
/// [step-with-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326967721
/// [step-env]: https://github.com/kjanat/action-ref-lab/blob/9dc5c2f2a3bb2939db2fa28826826928b214df3a/.github/workflows/probe-action-manifest-nested-6-levels.yml
/// [step-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48323976074
/// [runs-env]: https://github.com/kjanat/action-ref-lab/blob/96171f1a5f5d2fa14e7fecf3cff5f4df3b239948/.github/workflows/probe-insert-mapping-in-container-action-env.yml
/// [runs-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48330753408
/// [sequence-step-env]: https://github.com/kjanat/action-ref-lab/blob/c095d0e67b02c9fb8c04b7364e041e3280f82c10/.github/workflows/probe-insert-sequence-in-action-step-env.yml
/// [sequence-step-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48334686377
pub const INSERTED_COLLECTION_NOT_EXPECTED_IN_ACTION_MANIFEST: RuleCode = RuleCode::new(
    "inserted-collection-not-expected-in-action-manifest",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached(measured_on_github(&[
        github_probe_runs::INSERT_MAPPING_IN_ACTION_STEP_WITH_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_ACTION_STEP_ENV_PROBE,
        github_probe_runs::INSERT_MAPPING_IN_CONTAINER_ACTION_ENV_PROBE,
        github_probe_runs::INSERT_SEQUENCE_IN_ACTION_STEP_ENV_PROBE,
    ])),
);
pub const INVALID_SCALAR_TAG: RuleCode = rejected_by_github(
    "invalid-scalar-tag",
    actions_runner_source(WORKFLOW_YAML_READER, 72),
);

impl Rule for SyntaxCheck {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "syntax-check",
        "Report YAML, template and structure problems that GitHub Actions rejects or ignores",
        &[
            &UNKNOWN_KEY,
            &IGNORED_UNKNOWN_KEY,
            &MISSING_REQUIRED_KEY,
            &MISSING_ONE_OF_KEYS,
            &AMBIGUOUS_STEP_KIND,
            &WRONG_VALUE_SHAPE,
            &EMPTY_STRING,
            &EXPRESSION_NOT_ALLOWED,
            &DUPLICATE_KEY,
            &INSERTED_KEY_REPEATS_A_KEY,
            &DISALLOWED_VALUE,
            &INVALID_USES_REFERENCE,
            &INVALID_CONTAINER_IMAGE,
            &CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX,
            &NO_YAML_DOCUMENT,
            &NO_YAML_DOCUMENT_IN_ACTION_MANIFEST,
            &ADDITIONAL_YAML_DOCUMENT,
            &IGNORED_YAML_DOCUMENT,
            &UNKNOWN_EVENT,
            &FILE_DIALECT_VIOLATION,
            &INVALID_TEMPLATE,
            &TEMPLATE_LIMIT_EXCEEDED,
            &TEMPLATE_LIMIT_EXCEEDED_IN_ACTION_MANIFEST,
            &INVALID_SCALAR_TAG,
            &INSERTED_COLLECTION_NOT_EXPECTED,
            &INSERTED_COLLECTION_NOT_EXPECTED_IN_ACTION_MANIFEST,
            &yaml_syntax_codes::UNTERMINATED_QUOTED_SCALAR,
            &yaml_syntax_codes::INVALID_ESCAPE,
            &yaml_syntax_codes::TAB_IN_INDENTATION,
            &yaml_syntax_codes::UNEXPECTED_CHARACTER,
            &yaml_syntax_codes::MAPPING_VALUE_NOT_ALLOWED,
            &yaml_syntax_codes::MAPPING_KEY_NOT_ALLOWED,
            &yaml_syntax_codes::SEQUENCE_ENTRY_NOT_ALLOWED,
            &yaml_syntax_codes::UNTERMINATED_FLOW_COLLECTION,
            &yaml_syntax_codes::UNMATCHED_FLOW_COLLECTION_END,
            &yaml_syntax_codes::MISMATCHED_FLOW_COLLECTION_END,
            &yaml_syntax_codes::INVALID_BLOCK_SCALAR_HEADER,
            &yaml_syntax_codes::INVALID_DIRECTIVE,
            &yaml_syntax_codes::EMPTY_ANCHOR_NAME,
            &yaml_syntax_codes::EMPTY_ALIAS_NAME,
            &yaml_syntax_codes::INVALID_TAG,
            &yaml_syntax_codes::UNTERMINATED_VERBATIM_TAG,
            &yaml_syntax_codes::BAD_INDENTATION,
            &yaml_syntax_codes::MISSING_MAPPING_VALUE_INDICATOR,
            &yaml_syntax_codes::MISSING_SEQUENCE_ENTRY_INDICATOR,
            &yaml_syntax_codes::MISSING_FLOW_ENTRY_SEPARATOR,
            &yaml_syntax_codes::UNEXPECTED_TOKEN,
            &yaml_syntax_codes::CONTENT_AFTER_DOCUMENT_ROOT,
            &yaml_syntax_codes::UNDEFINED_ALIAS,
            &yaml_syntax_codes::DUPLICATE_ANCHOR,
            &yaml_syntax_codes::UNUSED_ANCHOR,
            &yaml_syntax_codes::ALIAS_WITH_PROPERTIES,
            &yaml_syntax_codes::DUPLICATE_NODE_PROPERTY,
            &yaml_syntax_codes::DUPLICATE_YAML_DIRECTIVE,
            &yaml_syntax_codes::UNSUPPORTED_YAML_VERSION,
            &yaml_syntax_codes::DIRECTIVE_WITHOUT_DOCUMENT_START,
            &yaml_syntax_codes::UNDEFINED_TAG_HANDLE,
            &yaml_syntax_codes::DUPLICATE_TAG_DIRECTIVE,
            &yaml_syntax_codes::NESTING_DEPTH_LIMIT_EXCEEDED,
            &yaml_syntax_codes::NODE_COUNT_LIMIT_EXCEEDED,
            &yaml_syntax_codes::UNKNOWN_DIRECTIVE,
            &yaml_syntax_codes::NON_SPECIFIC_TAG,
            &yaml_syntax_codes::COLON_INSIDE_FLOW_PLAIN_SCALAR,
            &yaml_syntax_codes::UNSUPPORTED_ANCHOR_NAME_CHARACTER,
            &yaml_syntax_codes::VALUE_INDICATOR_WITHOUT_KEY,
            &yaml_syntax_codes::DOCUMENT_END_MARKER_BEFORE_ANY_DOCUMENT,
            &yaml_syntax_codes::MISSING_DOCUMENT_START_MARKER,
            &yaml_syntax_codes::COMMENT_WITHOUT_PRECEDING_WHITESPACE,
            &yaml_syntax_codes::ESCAPED_SINGLE_QUOTE_IN_DOUBLE_QUOTED_SCALAR,
            &yaml_syntax_codes::FLOW_CONTENT_LINE_NOT_INDENTED,
            &yaml_syntax_codes::PLAIN_SCALAR_DASH_BEFORE_FLOW_INDICATOR,
            &yaml_syntax_codes::TAG_SUFFIX_CHARACTER_OUTSIDE_THE_YAML_SPECIFICATION,
            &yaml_syntax_codes::TAG_HANDLE_DECLARED_IN_AN_EARLIER_DOCUMENT,
        ],
    );

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let problems = subject.problems();
        for problem in &problems.yaml_syntax_problems {
            if yaml_syntax_problem_is_reported(problem.github_verdict(), subject.kind()) {
                let (code, message) = yaml_syntax_problem_wording(&problem.kind);
                report.report(code, problem.span, message);
            }
        }
        for problem in &problems.template_problems {
            let (code, message) = template_problem(problem);
            let code = match subject.kind() {
                DocumentKind::ActionManifest if code == &TEMPLATE_LIMIT_EXCEEDED => {
                    &TEMPLATE_LIMIT_EXCEEDED_IN_ACTION_MANIFEST
                }
                DocumentKind::ActionManifest | DocumentKind::Workflow => code,
            };
            report.report(code, problem.span, message);
        }
        for problem in problems
            .lowering_problems
            .iter()
            .filter(|problem| !is_permissions_problem(problem))
        {
            let (code, message) = match (&problem.kind, subject.origin()) {
                (
                    LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
                    DocumentOrigin::ProjectFile,
                ) => (
                    &CONTAINER_IMAGE_WITHOUT_DOCKER_PREFIX,
                    DiagnosticWording::stating(
                        "runs.image names a registry image without the docker:// prefix, and a call through owner/repository@ref fails when the job sets up",
                    )
                    .with_help("write the image as docker://<image>"),
                ),
                _ => lowering_problem(problem, subject.kind()),
            };
            let fix = match subject.origin() {
                DocumentOrigin::ProjectFile => lowering_problem_fix(context, subject, problem),
                DocumentOrigin::RemoteRepositoryFile => None,
            };
            report_with_fix_when_available(report, code, problem.span, message, fix);
        }
    }
}

fn lowering_problem_fix(
    context: &RuleContext<'_, DocumentFile>,
    document: &ProjectDocument,
    problem: &LoweringProblem,
) -> Option<ProposedFix> {
    match &problem.kind {
        LoweringProblemKind::UnknownKey {
            key,
            valid_keys,
            valid_keys_in_the_mapping,
            unknown_keys_in_the_mapping,
            ..
        } => {
            let unknown_keys: Vec<&str> = unknown_keys_in_the_mapping
                .iter()
                .map(String::as_str)
                .collect();
            let absent_valid_keys: Vec<&str> = valid_keys
                .iter()
                .copied()
                .filter(|valid| !valid_keys_in_the_mapping.contains(valid))
                .collect();
            close_spelling_rename_of_unknown_key(
                context,
                problem.span,
                key,
                &unknown_keys,
                &absent_valid_keys,
            )
        }
        LoweringProblemKind::UnknownEvent { name } => {
            let events_in_the_workflow: Vec<&str> = document
                .workflow()
                .and_then(|workflow| workflow.triggers.as_ref())
                .into_iter()
                .flat_map(|triggers| &triggers.triggers)
                .filter_map(|trigger| match &trigger.event.value {
                    TriggerEventName::Known(event) => TRIGGER_EVENT_NAMES
                        .iter()
                        .find(|(known, _)| known == event)
                        .map(|(_, event_name)| *event_name),
                    TriggerEventName::Unrecognized(_) => None,
                })
                .collect();
            let unknown_events: Vec<&str> = document
                .problems()
                .lowering_problems
                .iter()
                .filter_map(|problem| {
                    let LoweringProblemKind::UnknownEvent { name } = &problem.kind else {
                        return None;
                    };
                    Some(name.as_str())
                })
                .collect();
            let absent_events: Vec<&str> = TRIGGER_EVENT_NAMES
                .iter()
                .map(|(_, event_name)| *event_name)
                .filter(|event_name| !events_in_the_workflow.contains(event_name))
                .collect();
            close_spelling_rename_of_unknown_key(
                context,
                problem.span,
                name,
                &unknown_events,
                &absent_events,
            )
        }
        LoweringProblemKind::DisallowedValue { found, allowed, .. } => {
            close_spelling_rename(context, problem.span, found, allowed.iter().copied())
        }
        LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry => {
            let image = editable_source_text(context, problem.span)?;
            let written_as_plain_scalar = image
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
                && !image.contains(char::is_whitespace)
                && !image.contains("${{");
            if !written_as_plain_scalar {
                return None;
            }
            let prefixed = format!("docker://{image}");
            let edit = verbatim_scalar_replacement(context, problem.span, image, prefixed.clone())?;
            Some(ProposedFix {
                title: format!("Write \"{prefixed}\""),
                applicability: FixApplicability::Safe,
                edits: vec![edit],
            })
        }
        LoweringProblemKind::InvalidUsesReference {
            reason: UnknownUsesReason::SelfRepositoryPathWithRef,
        } => self_repository_ref_deletion(context, problem.span),
        LoweringProblemKind::InvalidUsesReference { .. }
        | LoweringProblemKind::MissingRequiredKey { .. }
        | LoweringProblemKind::MissingOneOfKeys { .. }
        | LoweringProblemKind::AmbiguousStepKind { .. }
        | LoweringProblemKind::WrongValueShape { .. }
        | LoweringProblemKind::EmptyString
        | LoweringProblemKind::ExpressionNotAllowed { .. }
        | LoweringProblemKind::DuplicateKey { .. }
        | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
        | LoweringProblemKind::NoYamlDocument
        | LoweringProblemKind::AdditionalYamlDocument { .. }
        | LoweringProblemKind::DialectViolation { .. }
        | LoweringProblemKind::InsertedCollectionNotExpected { .. } => None,
    }
}

fn self_repository_ref_deletion(
    context: &RuleContext<'_, DocumentFile>,
    span: Span,
) -> Option<ProposedFix> {
    let uses = editable_source_text(context, span)?;
    if !uses.starts_with('$') || uses.contains(char::is_whitespace) {
        return None;
    }
    let at = uses.find('@')?;
    let git_ref = uses.get(at..)?;
    let deleted = Span::new(
        ByteOffset::from_usize(span.start().to_usize() + at)?,
        span.end(),
    )?;
    Some(ProposedFix {
        title: format!("Delete \"{git_ref}\""),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span: deleted,
            replacement: String::new(),
        }],
    })
}

pub(crate) fn template_problem(
    problem: &TemplateProblem,
) -> (&'static RuleCode, DiagnosticWording) {
    let (code, statement) = template_problem_statement(problem);
    (code, DiagnosticWording::stating(statement))
}

fn template_problem_statement(problem: &TemplateProblem) -> (&'static RuleCode, String) {
    match &problem.kind {
        TemplateProblemKind::UnterminatedExpression { .. } => (
            &INVALID_TEMPLATE,
            "expression opened with \"${{\" has no closing \"}}\"".to_owned(),
        ),
        TemplateProblemKind::InsertDirectiveWithParameters { parameter_count } => (
            &INVALID_TEMPLATE,
            format!("${{{{ insert }}}} takes no parameters, and this one has {parameter_count}"),
        ),
        TemplateProblemKind::InsertDirectiveWithSurroundingText => (
            &INVALID_TEMPLATE,
            "${{ insert }} must be the whole mapping key".to_owned(),
        ),
        TemplateProblemKind::InsertDirectiveOutsideMappingKey => (
            &INVALID_TEMPLATE,
            "${{ insert }} can only be a mapping key".to_owned(),
        ),
        TemplateProblemKind::NonScalarMappingKey => (
            &INVALID_TEMPLATE,
            "mapping key is a collection, and GitHub Actions accepts only scalar keys".to_owned(),
        ),
        TemplateProblemKind::RecursiveAlias { .. } => (
            &INVALID_TEMPLATE,
            "alias refers to a node that contains the alias".to_owned(),
        ),
        TemplateProblemKind::RunnerYamlEventLimitExceeded { limit } => (
            &TEMPLATE_LIMIT_EXCEEDED,
            format!("document expands to more than {limit} YAML events, the runner's limit"),
        ),
        TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit } => (
            &TEMPLATE_LIMIT_EXCEEDED,
            format!("document nests deeper than {limit} levels after aliases expand"),
        ),
        TemplateProblemKind::TagNotAllowedOnScalarStyle { style } => (
            &INVALID_SCALAR_TAG,
            format!(
                "a tag on a {} scalar is not allowed",
                scalar_style_name(*style)
            ),
        ),
        TemplateProblemKind::UnsupportedScalarTag { resolved_tag } => (
            &INVALID_SCALAR_TAG,
            match resolved_tag {
                Some(tag) => format!("tag {tag} is not a YAML core schema scalar tag"),
                None => "tag cannot be resolved".to_owned(),
            },
        ),
        TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind } => (
            &INVALID_SCALAR_TAG,
            format!(
                "scalar does not match its {} tag",
                core_schema_kind_name(*tag_kind)
            ),
        ),
    }
}

pub(crate) fn lowering_problem(
    problem: &LoweringProblem,
    document: DocumentKind,
) -> (&'static RuleCode, DiagnosticWording) {
    let (code, statement) = lowering_problem_statement(problem, document);
    let wording = DiagnosticWording::stating(statement);
    let wording = match &problem.kind {
        LoweringProblemKind::UnknownKey { valid_keys, .. } if !valid_keys.is_empty() => {
            wording.with_help(format!("valid keys are {}", quoted_list(valid_keys)))
        }
        LoweringProblemKind::AdditionalYamlDocument { .. } => {
            wording.with_help("remove this document or move it to its own file")
        }
        LoweringProblemKind::UnknownKey { .. }
        | LoweringProblemKind::MissingRequiredKey { .. }
        | LoweringProblemKind::MissingOneOfKeys { .. }
        | LoweringProblemKind::AmbiguousStepKind { .. }
        | LoweringProblemKind::WrongValueShape { .. }
        | LoweringProblemKind::EmptyString
        | LoweringProblemKind::ExpressionNotAllowed { .. }
        | LoweringProblemKind::DuplicateKey { .. }
        | LoweringProblemKind::InsertedKeyRepeatsAKey { .. }
        | LoweringProblemKind::DisallowedValue { .. }
        | LoweringProblemKind::InvalidUsesReference { .. }
        | LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry
        | LoweringProblemKind::UnknownEvent { .. }
        | LoweringProblemKind::DialectViolation { .. } => wording,
        LoweringProblemKind::NoYamlDocument => wording.with_help(match document {
            DocumentKind::Workflow => "add the keys on and jobs, or delete the file",
            DocumentKind::ActionManifest => "add the keys name, description and runs, or delete the file",
        }),
        LoweringProblemKind::InsertedCollectionNotExpected { definition, .. } => wording
            .with_help(format!(
                "write the entries under \"{}\" without ${{{{ insert }}}}, or insert them from an expression such as ${{{{ fromJSON('{{\"A\":\"b\"}}') }}}}",
                definition.schema_name()
            )),
    };
    (code, wording)
}

fn lowering_problem_statement(
    problem: &LoweringProblem,
    document: DocumentKind,
) -> (&'static RuleCode, String) {
    match &problem.kind {
        LoweringProblemKind::UnknownKey {
            key,
            position,
            acceptance,
            ..
        } => {
            let code = match acceptance {
                GithubAcceptance::Rejected => &UNKNOWN_KEY,
                GithubAcceptance::Ignored => &IGNORED_UNKNOWN_KEY,
            };
            let consequence = match acceptance {
                GithubAcceptance::Rejected => "",
                GithubAcceptance::Ignored => ", and GitHub Actions ignores it",
            };
            (
                code,
                format!(
                    "key \"{key}\" is unknown in {}{consequence}",
                    mapping_position_name(*position)
                ),
            )
        }
        LoweringProblemKind::MissingRequiredKey { key, position } => (
            &MISSING_REQUIRED_KEY,
            format!(
                "{} needs key \"{key}\"",
                mapping_position_name(*position)
            ),
        ),
        LoweringProblemKind::MissingOneOfKeys { keys, position } => (
            &MISSING_ONE_OF_KEYS,
            format!(
                "{} needs one of the keys {}",
                mapping_position_name(*position),
                quoted_list(keys)
            ),
        ),
        LoweringProblemKind::AmbiguousStepKind { keys, .. } => (
            &AMBIGUOUS_STEP_KIND,
            format!(
                "step has the keys {}, and a step takes exactly one of them",
                quoted_list(keys)
            ),
        ),
        LoweringProblemKind::WrongValueShape { expected, found } => (
            &WRONG_VALUE_SHAPE,
            format!(
                "value is {}, and {} is expected here",
                found_shape_name(*found),
                expected
                    .iter()
                    .map(|shape| expected_shape_name(*shape))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ),
        ),
        LoweringProblemKind::EmptyString => (
            &EMPTY_STRING,
            "value is an empty string, and this key needs text".to_owned(),
        ),
        LoweringProblemKind::ExpressionNotAllowed { usage } => (
            &EXPRESSION_NOT_ALLOWED,
            match usage {
                ExpressionUsage::Value => "this value cannot contain an expression".to_owned(),
                ExpressionUsage::MappingKey => {
                    "this mapping key cannot be an expression".to_owned()
                }
                ExpressionUsage::InsertDirective => "${{ insert }} is not allowed here".to_owned(),
            },
        ),
        LoweringProblemKind::DuplicateKey { key, .. } => (
            &DUPLICATE_KEY,
            format!("key \"{key}\" appears earlier in this mapping"),
        ),
        LoweringProblemKind::InsertedKeyRepeatsAKey { key, .. } => (
            &INSERTED_KEY_REPEATS_A_KEY,
            format!(
                "inserted key \"{key}\" appears earlier in the mapping it is inserted into, and GitHub fails the run at startup"
            ),
        ),
        LoweringProblemKind::DisallowedValue {
            domain,
            found,
            allowed,
        } => (
            &DISALLOWED_VALUE,
            format!(
                "{} \"{found}\" is not one of {}",
                value_domain_name(*domain),
                quoted_list(allowed)
            ),
        ),
        LoweringProblemKind::InvalidUsesReference { reason } => (
            &INVALID_USES_REFERENCE,
            uses_reason_message(*reason).to_owned(),
        ),
        LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry => (
            &INVALID_CONTAINER_IMAGE,
            "runs.image names a registry image without the docker:// prefix, and the runner fails the job that calls this action by owner/repository@ref when the job sets up".to_owned(),
        ),
        LoweringProblemKind::UnknownEvent { name } => (
            &UNKNOWN_EVENT,
            format!(
                "event \"{name}\" is unknown, and GitHub Actions rejects a workflow with an unknown event"
            ),
        ),
        LoweringProblemKind::NoYamlDocument => match document {
            DocumentKind::Workflow => (
                &NO_YAML_DOCUMENT,
                "the workflow file holds no YAML document, and GitHub rejects the workflow file"
                    .to_owned(),
            ),
            DocumentKind::ActionManifest => (
                &NO_YAML_DOCUMENT_IN_ACTION_MANIFEST,
                "the action manifest holds no YAML document, and the runner fails the step that uses the action"
                    .to_owned(),
            ),
        },
        LoweringProblemKind::AdditionalYamlDocument {
            handling: AdditionalYamlDocuments::IgnoredAfterTheFirst,
        } => (
            &IGNORED_YAML_DOCUMENT,
            "another YAML document starts here, and GitHub Actions reads the first document of a workflow file and ignores the later ones".to_owned(),
        ),
        LoweringProblemKind::AdditionalYamlDocument {
            handling: AdditionalYamlDocuments::RejectTheFile,
        } => (
            &ADDITIONAL_YAML_DOCUMENT,
            "another YAML document starts here, and the runner rejects an action manifest with more than one document".to_owned(),
        ),
        LoweringProblemKind::DialectViolation {
            violation,
            document,
        } => {
            let document = match document {
                DocumentKind::Workflow => "a workflow file",
                DocumentKind::ActionManifest => "an action manifest",
            };
            let feature = match violation {
                DialectViolation::AnchorNotSupported => "YAML anchors",
                DialectViolation::AliasNotSupported => "YAML aliases",
                DialectViolation::MergeKeyNotSupported => "YAML merge keys",
            };
            (
                &FILE_DIALECT_VIOLATION,
                format!("GitHub Actions rejects {feature} in {document}"),
            )
        }
        LoweringProblemKind::InsertedCollectionNotExpected {
            collection,
            definition,
            document,
        } => {
            let collection = match collection {
                InsertedCollection::Mapping => "a mapping",
                InsertedCollection::Sequence => "a sequence",
            };
            let (code, consequence) = match document {
                DocumentKind::Workflow => (
                    &INSERTED_COLLECTION_NOT_EXPECTED,
                    "GitHub Actions rejects the file",
                ),
                DocumentKind::ActionManifest => (
                    &INSERTED_COLLECTION_NOT_EXPECTED_IN_ACTION_MANIFEST,
                    "the runner fails the step",
                ),
            };
            (
                code,
                format!(
                    "the value of ${{{{ insert }}}} is {collection} in \"{}\", and {consequence}",
                    definition.schema_name()
                ),
            )
        }
    }
}

fn quoted_list(items: &[&str]) -> String {
    items
        .iter()
        .map(|item| format!("\"{item}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

fn expected_shape_name(shape: ExpectedShape) -> &'static str {
    match shape {
        ExpectedShape::Mapping => "a mapping",
        ExpectedShape::Sequence => "a sequence",
        ExpectedShape::String => "a string",
        ExpectedShape::Boolean => "a boolean",
        ExpectedShape::Number => "a number",
        ExpectedShape::Null => "null",
    }
}

fn found_shape_name(shape: FoundShape) -> &'static str {
    match shape {
        FoundShape::Null => "null",
        FoundShape::Boolean => "a boolean",
        FoundShape::Number => "a number",
        FoundShape::String => "a string",
        FoundShape::Sequence => "a sequence",
        FoundShape::Mapping => "a mapping",
    }
}

fn value_domain_name(domain: ValueDomain) -> &'static str {
    match domain {
        ValueDomain::PermissionsShorthand => "permissions value",
        ValueDomain::PermissionLevel { .. } => "permission level",
        ValueDomain::WorkflowCallInputType => "workflow_call input type",
        ValueDomain::WorkflowDispatchInputType => "workflow_dispatch input type",
        ValueDomain::ConcurrencyQueue => "concurrency queue",
        ValueDomain::CacheMode => "cache-mode value",
        ValueDomain::ActionRuntime => "runs.using value",
        ValueDomain::BrandingColor => "branding color",
        ValueDomain::CalledWorkflowSecrets => "secrets value",
    }
}

fn uses_reason_message(reason: UnknownUsesReason) -> &'static str {
    match reason {
        UnknownUsesReason::Empty => "uses value is empty",
        UnknownUsesReason::ContainsExpression => "uses value cannot contain an expression",
        UnknownUsesReason::SelfRepositoryPathWithRef => {
            "a path in this repository is read at the same revision and takes no @ref"
        }
        UnknownUsesReason::MissingRef => "repository reference has no @ref",
        UnknownUsesReason::RepeatedAtSign => "repository reference has more than one @",
        UnknownUsesReason::MissingOwner => {
            "repository reference has no owner/ before the repository name"
        }
        UnknownUsesReason::EmptyOwnerRepositoryOrRef => {
            "repository reference has an empty owner, repository or ref"
        }
        UnknownUsesReason::UnusableHostUrl => "host URL of the reference is unusable",
        UnknownUsesReason::PathDoesNotIdentifyRepository => {
            "reference path does not identify an owner and a repository"
        }
    }
}

pub(crate) fn code_point(character: char) -> String {
    format!("U+{:04X}", u32::from(character))
}

fn scalar_style_name(style: ScalarStyle) -> &'static str {
    match style {
        ScalarStyle::Plain => "plain",
        ScalarStyle::SingleQuoted => "single-quoted",
        ScalarStyle::DoubleQuoted => "double-quoted",
        ScalarStyle::Literal(_) => "literal block",
        ScalarStyle::Folded(_) => "folded block",
    }
}

fn core_schema_kind_name(kind: CoreSchemaScalarKind) -> &'static str {
    match kind {
        CoreSchemaScalarKind::Null => "null",
        CoreSchemaScalarKind::Boolean => "boolean",
        CoreSchemaScalarKind::Integer => "integer",
        CoreSchemaScalarKind::FloatingPoint => "floating-point",
        CoreSchemaScalarKind::String => "string",
    }
}
