use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::ValueType;
use actionlint_github_runner_compatibility::{
    compare_ordinal_ignore_case, equals_ordinal_ignore_case,
};
use actionlint_project_model::UsesLocation;
use actionlint_rule_api::{
    GithubRunEffect, JobCacheMode, Reporter, ReusableWorkflowCall, ReusableWorkflowCallView,
    ReusableWorkflowCallee, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
};
use actionlint_semantic_facts::{
    CacheModeGrant, CallableContract, ExpressionInputValue, PermissionGrant,
};
use actionlint_workflow_model::{
    CacheMode, CalledWorkflowSecrets, Permissions, ScalarValue, Spanned, Templated,
    TemplatedMapping, TemplatedMappingEntry, Workflow, WorkflowCallInputType,
};

use crate::cache_operation::{cache_access, cache_mode_spelling};
use crate::github_probe_runs;
use crate::permission_levels::{access_of, all_permission_scopes};
use crate::source_text_edits::{
    close_spelling_rename, expression_wrapped_in_function_fix, report_with_fix_when_available,
};
use crate::workflow_call_interface::{expected_value_of_input_type, literal_matches_input_type};

pub struct WorkflowCall;

/// The workflow parser rejects a call without a required input or secret and a call that passes an
/// undeclared one.
///
/// - a missing required input: [`inputs.ts`, line 28][missing-input]
/// - an undeclared input: [`inputs.ts`, line 36][undeclared-input]
/// - a missing required secret: [`secrets.ts`, line 30][missing-secret]
/// - an undeclared secret: [`secrets.ts`, line 39][undeclared-secret]
///
/// [missing-input]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/inputs.ts#L28
/// [undeclared-input]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/inputs.ts#L36
/// [missing-secret]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/secrets.ts#L30
/// [undeclared-secret]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/secrets.ts#L39
pub const REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED: RuleCode = RuleCode {
    name: "required-input-not-supplied",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::REQUIRED_INPUT_NOT_SUPPLIED_PROBE],
        },
    ),
};

pub const INPUT_NOT_DECLARED_BY_WORKFLOW: RuleCode = RuleCode {
    name: "input-not-declared-by-workflow",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::INPUT_NOT_DECLARED_BY_WORKFLOW_PROBE],
        },
    ),
};

pub const INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE: RuleCode = RuleCode {
    name: "input-value-does-not-match-input-type",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::NUMBER_INPUT_GIVEN_A_WORD_PROBE,
                github_probe_runs::NULL_VALUE_FOR_NUMBER_INPUT_PROBE,
                github_probe_runs::BOOLEAN_INPUT_GIVEN_YES_PROBE,
                github_probe_runs::BOOLEAN_INPUT_GIVEN_A_QUOTED_WORD_PROBE,
                github_probe_runs::NULL_VALUE_FOR_BOOLEAN_INPUT_PROBE,
                github_probe_runs::NUMBER_INPUT_GIVEN_A_FORMATTED_WORD_PROBE,
                github_probe_runs::NUMBER_INPUT_GIVEN_EXPRESSION_TRUE_PROBE,
                github_probe_runs::NUMBER_INPUT_GIVEN_EXPRESSION_STRING_FIVE_PROBE,
                github_probe_runs::BOOLEAN_INPUT_GIVEN_EXPRESSION_ONE_PROBE,
                github_probe_runs::BOOLEAN_INPUT_GIVEN_EXPRESSION_STRING_TRUE_PROBE,
                github_probe_runs::NUMBER_INPUT_GIVEN_QUOTED_FIVE_PROBE,
                github_probe_runs::BOOLEAN_INPUT_GIVEN_QUOTED_TRUE_PROBE,
                github_probe_runs::NUMBER_INPUT_GIVEN_GITHUB_RUN_NUMBER_PROBE,
                github_probe_runs::WRONG_INPUT_TYPE_CALL_PROBE,
                github_probe_runs::WRONG_INPUT_TYPE_CALL_IN_SKIPPED_JOB_PROBE,
            ],
        },
    ),
};

pub const REQUIRED_SECRET_NOT_SUPPLIED: RuleCode = RuleCode {
    name: "required-secret-not-supplied",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::REQUIRED_SECRET_NOT_SUPPLIED_PROBE],
        },
    ),
};

pub const SECRET_NOT_DECLARED_BY_WORKFLOW: RuleCode = RuleCode {
    name: "secret-not-declared-by-workflow",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::SECRET_NOT_DECLARED_BY_WORKFLOW_PROBE],
        },
    ),
};

pub const CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS: RuleCode = RuleCode {
    name: "called-workflow-requests-more-permissions",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::PERMISSIONS_THROUGH_INTERMEDIATE_PROBE],
        },
    ),
};

/// GitHub fails the run at startup when a called job asks for more cache access than the caller
/// grants, also through a nested call.
///
/// - a `cache-mode: read` caller calls a job with `cache-mode: write`: the run failed at startup
///   ([probe file][direct], [run][direct-run])
/// - a `cache-mode: read` caller calls a job that calls a `cache-mode: write` job: the run failed
///   at startup ([probe file][nested], [run][nested-run])
///
/// [direct]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-caller-read-cache-mode-calls-a-write-cache-mode-job.yml
/// [direct-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279366
/// [nested]: https://github.com/kjanat/action-ref-lab/blob/36ad02dd929489005fc13dfdb5ce5a5c30a423be/.github/workflows/probe-caller-read-cache-mode-calls-a-job-calling-a-write-cache-mode-job.yml
/// [nested-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326279348
pub const CALLED_WORKFLOW_REQUESTS_MORE_CACHE_ACCESS: RuleCode = RuleCode {
    name: "called-workflow-requests-more-cache-access",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::CALLER_READ_CACHE_MODE_CALLS_A_WRITE_CACHE_MODE_JOB_PROBE,
                github_probe_runs::CALLER_READ_CACHE_MODE_CALLS_A_JOB_CALLING_A_WRITE_CACHE_MODE_JOB_PROBE,
            ],
        },
    ),
};

pub const REUSABLE_WORKFLOW_FILE_NOT_FOUND: RuleCode = RuleCode {
    name: "reusable-workflow-file-not-found",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::CALL_OF_A_MISSING_WORKFLOW_FILE_PROBE],
        },
    ),
};

pub const CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER: RuleCode = RuleCode {
    name: "called-workflow-lacks-workflow-call-trigger",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::CALL_OF_A_PUSH_ONLY_WORKFLOW_PROBE],
        },
    ),
};

pub const REUSABLE_WORKFLOW_CALL_CYCLE: RuleCode = RuleCode {
    name: "reusable-workflow-call-cycle",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::CALL_CYCLE_PROBE],
        },
    ),
};

/// A top-level workflow can nest ten calls, and GitHub rejects the eleventh.
///
/// - ten nested calls: the workflow ran ([probe file][chain-of-eleven-workflows],
///   [run][chain-of-eleven-workflows-run])
/// - eleven nested calls: GitHub rejected the workflow file at load
///   ([probe file][chain-of-twelve-workflows], [run][chain-of-twelve-workflows-run])
///
/// [chain-of-eleven-workflows]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-chain-of-eleven-workflows.yml
/// [chain-of-eleven-workflows-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514975
/// [chain-of-twelve-workflows]: https://github.com/kjanat/action-ref-lab/blob/a9bd6a0df1f467b141110aa8d1d9a2968ce88e19/.github/workflows/probe-chain-of-twelve-workflows.yml
/// [chain-of-twelve-workflows-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144891352
pub const MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS: usize = 10;

pub const REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY: RuleCode = RuleCode {
    name: "reusable-workflow-nested-too-deeply",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::CHAIN_OF_TWELVE_WORKFLOWS_PROBE,
                github_probe_runs::CHAIN_OF_TWENTY_WORKFLOWS_PROBE,
                github_probe_runs::CHAIN_OF_FIFTY_WORKFLOWS_PROBE,
            ],
        },
    ),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParameterKind {
    Input,
    Secret,
}

impl ParameterKind {
    fn noun(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Secret => "secret",
        }
    }

    fn missing_code(self) -> &'static RuleCode {
        match self {
            Self::Input => &REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED,
            Self::Secret => &REQUIRED_SECRET_NOT_SUPPLIED,
        }
    }

    fn undeclared_code(self) -> &'static RuleCode {
        match self {
            Self::Input => &INPUT_NOT_DECLARED_BY_WORKFLOW,
            Self::Secret => &SECRET_NOT_DECLARED_BY_WORKFLOW,
        }
    }

    fn how_to_supply(self) -> &'static str {
        match self {
            Self::Input => "supply it under \"with\"",
            Self::Secret => "pass it under \"secrets\" or pass \"secrets: inherit\"",
        }
    }
}

struct DeclaredParameter<'project> {
    name: &'project str,
    required: bool,
}

struct SuppliedParameters<'project> {
    names: Vec<&'project Spanned<String>>,
    every_name_is_literal: bool,
}

impl Rule for WorkflowCall {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-call",
        description: "Check the reusable workflow a job calls and the inputs, secrets and \
                      permissions the job passes to it",
        codes: &[
            &REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED,
            &INPUT_NOT_DECLARED_BY_WORKFLOW,
            &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
            &REQUIRED_SECRET_NOT_SUPPLIED,
            &SECRET_NOT_DECLARED_BY_WORKFLOW,
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
            &CALLED_WORKFLOW_REQUESTS_MORE_CACHE_ACCESS,
            &REUSABLE_WORKFLOW_FILE_NOT_FOUND,
            &CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER,
            &REUSABLE_WORKFLOW_CALL_CYCLE,
            &REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        let uses = &subject.uses.text;
        let nested_calls = subject.deepest_call_chain_to_calling_workflow.len() + 1;
        if nested_calls == MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS + 1 {
            report.report_through_calls(
                &REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY,
                uses.span,
                &subject.deepest_call_chain_to_calling_workflow,
                format!(
                    "this call of reusable workflow \"{}\" is nested call {nested_calls} below \
                     the top-level workflow, and GitHub rejects the top-level workflow when it \
                     nests more than {MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS} calls",
                    uses.value
                ),
            );
        }
        let (called, trigger, calls_back_into_caller) = match context.callee() {
            ReusableWorkflowCallee::Callable {
                document,
                trigger,
                calls_back_into_caller,
            } => match document.workflow() {
                Some(called) => (called, trigger, calls_back_into_caller),
                None => return,
            },
            ReusableWorkflowCallee::LocalWorkflowFileMissing => {
                // GitHub rejects a workflow that calls a missing workflow file.
                //
                // - missing callee: GitHub rejected the workflow file at load
                //   ([probe file][call-of-a-missing-workflow-file],
                //   [run][call-of-a-missing-workflow-file-run])
                //
                // [call-of-a-missing-workflow-file]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-call-of-a-missing-workflow-file.yml
                // [call-of-a-missing-workflow-file-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144513722
                report.report(
                    &REUSABLE_WORKFLOW_FILE_NOT_FOUND,
                    uses.span,
                    format!(
                        "reusable workflow \"{}\" names a file absent from this repository, and \
                         GitHub fails the run that calls it",
                        uses.value
                    ),
                );
                return;
            }
            ReusableWorkflowCallee::LacksWorkflowCallTrigger { .. } => {
                // GitHub rejects a workflow that calls a workflow without the workflow_call
                // trigger.
                //
                // - callee triggered by push only: GitHub rejected the workflow file at load
                //   ([probe file][call-of-a-push-only-workflow],
                //   [run][call-of-a-push-only-workflow-run])
                //
                // [call-of-a-push-only-workflow]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-call-of-a-push-only-workflow.yml
                // [call-of-a-push-only-workflow-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144513713
                report.report(
                    &CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER,
                    uses.span,
                    format!(
                        "workflow \"{}\" lacks the workflow_call trigger, and GitHub calls only a \
                         workflow that declares it",
                        uses.value
                    ),
                );
                return;
            }
            ReusableWorkflowCallee::Unavailable(_) | ReusableWorkflowCallee::Unresolved => return,
        };
        if calls_back_into_caller {
            // GitHub rejects a push-triggered workflow in a loop of workflow calls.
            //
            // - call cycle: GitHub rejected the workflow file at load ([probe file][call-cycle],
            //   [run][call-cycle-run])
            //
            // [call-cycle]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-call-cycle.yml
            // [call-cycle-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126720990
            report.report(
                &REUSABLE_WORKFLOW_CALL_CYCLE,
                uses.span,
                format!(
                    "reusable workflow \"{}\" leads back to this workflow, and GitHub rejects a \
                     loop of workflow calls",
                    uses.value
                ),
            );
        }
        if let PermissionGrant::Declared(allowed) = context.inherited().permissions {
            check_permissions(report, uses, allowed, called);
        }
        match &context.inherited().cache_mode {
            JobCacheMode::DeclaredByTheJob(allowed)
            | JobCacheMode::DeclaredByTheWorkflow(allowed) => {
                check_cache_mode_ceiling(report, uses, allowed.value, &[], called);
            }
            JobCacheMode::InheritedFromCallers(callers) => {
                for caller in callers {
                    if let CacheModeGrant::Declared(allowed) = caller.grant {
                        check_cache_mode_ceiling(
                            report,
                            uses,
                            allowed.value,
                            &caller.called_through,
                            called,
                        );
                    }
                }
            }
        }
        let contract = trigger.contract();
        check_input_types(report, uses, &contract, subject.call.inputs.as_ref());
        check_expression_input_types(
            context,
            report,
            uses,
            &contract,
            &subject.expression_input_values,
        );
        let inputs: Vec<DeclaredParameter<'_>> = contract
            .inputs
            .iter()
            .map(|input| DeclaredParameter {
                name: &input.name.value,
                required: input.required,
            })
            .collect();
        check_parameters(
            context,
            report,
            uses,
            ParameterKind::Input,
            &inputs,
            &supplied_parameters(subject.call.inputs.as_ref()),
        );
        let passed = match &subject.call.secrets {
            Some(CalledWorkflowSecrets::Inherit { .. }) => return,
            Some(CalledWorkflowSecrets::Passed(secrets)) => supplied_parameters(Some(secrets)),
            None => SuppliedParameters {
                names: Vec::new(),
                every_name_is_literal: true,
            },
        };
        let secrets: Vec<DeclaredParameter<'_>> = contract
            .secrets
            .iter()
            .map(|secret| DeclaredParameter {
                name: &secret.name.value,
                required: secret.required,
            })
            .collect();
        check_parameters(
            context,
            report,
            uses,
            ParameterKind::Secret,
            &secrets,
            &passed,
        );
    }
}

/// GitHub fails a call that passes a word or an empty value to a number or boolean input.
/// It passes null, ~ or an empty value to a string input as an empty string.
///
/// - `timeout: bananas`: the run failed at startup ([probe file][number-input-given-a-word],
///   [run][number-input-given-a-word-run])
/// - `timeout:` with an empty value: the run failed at startup
///   ([probe file][null-value-for-number-input], [run][null-value-for-number-input-run])
/// - `verbose: yes`: the run failed at startup ([probe file][boolean-input-given-yes],
///   [run][boolean-input-given-yes-run])
/// - `verbose: 'foo!'`: the run failed at startup ([probe file][boolean-input-given-a-quoted-word],
///   [run][boolean-input-given-a-quoted-word-run])
/// - `verbose:` with an empty value: the run failed at startup
///   ([probe file][null-value-for-boolean-input], [run][null-value-for-boolean-input-run])
/// - `label: null`: the workflow ran ([probe file][null-literal-for-string-input],
///   [run][null-literal-for-string-input-run])
/// - `label: ~`: the workflow ran ([probe file][tilde-for-string-input],
///   [run][tilde-for-string-input-run])
/// - `label:` with an empty value: the workflow ran ([probe file][null-value-for-string-input],
///   [run][null-value-for-string-input-run])
///
/// [number-input-given-a-word]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-number-input-given-a-word.yml
/// [number-input-given-a-word-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721576
/// [null-value-for-number-input]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-null-value-for-number-input.yml
/// [null-value-for-number-input-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721104
/// [boolean-input-given-yes]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-boolean-input-given-yes.yml
/// [boolean-input-given-yes-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721185
/// [boolean-input-given-a-quoted-word]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-boolean-input-given-a-quoted-word.yml
/// [boolean-input-given-a-quoted-word-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721506
/// [null-value-for-boolean-input]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-null-value-for-boolean-input.yml
/// [null-value-for-boolean-input-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721605
/// [null-literal-for-string-input]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-null-literal-for-string-input.yml
/// [null-literal-for-string-input-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721239
/// [tilde-for-string-input]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-tilde-for-string-input.yml
/// [tilde-for-string-input-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721445
/// [null-value-for-string-input]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-null-value-for-string-input.yml
/// [null-value-for-string-input-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721106
fn check_input_types(
    report: &mut Reporter,
    uses: &Spanned<String>,
    contract: &CallableContract<'_>,
    supplied: Option<&TemplatedMapping<Templated<ScalarValue>>>,
) {
    for entry in supplied.iter().flat_map(|mapping| &mapping.entries) {
        let TemplatedMappingEntry::Named {
            name,
            value: Templated::Literal(value),
        } = entry
        else {
            continue;
        };
        let Some(input_type) = contract
            .inputs
            .iter()
            .find(|input| equals_ordinal_ignore_case(&input.name.value, &name.value))
            .and_then(|input| input.input_type)
        else {
            continue;
        };
        if !literal_matches_input_type(input_type, &value.value) {
            report.report(
                &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
                value.span,
                format!(
                    "value of input \"{}\" must be {}, the type reusable workflow \"{}\" declares \
                     for it",
                    name.value,
                    expected_value_of_input_type(input_type),
                    uses.value
                ),
            );
        }
    }
}

/// GitHub fails a call whose expression gives a string or a boolean to a number input, or a number
/// or a string to a boolean input.
/// It passes a number or a boolean to a string input as text, and `fromJSON` turns a context string
/// into a number.
///
/// - `qty: ${{ format('qty-{0}', github.run_id) }}`: the run failed before any job ran
///   ([probe file][number-input-given-a-formatted-word],
///   [run][number-input-given-a-formatted-word-run])
/// - `qty: ${{ true }}`: the run failed before any job ran
///   ([probe file][number-input-given-expression-true],
///   [run][number-input-given-expression-true-run])
/// - `qty: ${{ '5' }}`: the run failed at startup
///   ([probe file][number-input-given-expression-string-five],
///   [run][number-input-given-expression-string-five-run])
/// - `flag: ${{ 1 }}`: the run failed before any job ran
///   ([probe file][boolean-input-given-expression-one],
///   [run][boolean-input-given-expression-one-run])
/// - `flag: ${{ 'true' }}`: the run failed at startup
///   ([probe file][boolean-input-given-expression-string-true],
///   [run][boolean-input-given-expression-string-true-run])
/// - `qty: ${{ github.run_number }}`: the run failed before any job ran
///   ([probe file][number-input-given-github-run-number],
///   [run][number-input-given-github-run-number-run])
/// - `label: ${{ 5 }}`: the workflow ran ([probe file][string-input-given-expression-five],
///   [run][string-input-given-expression-five-run])
/// - `label: ${{ true }}`: the workflow ran ([probe file][string-input-given-expression-true],
///   [run][string-input-given-expression-true-run])
/// - `qty: ${{ fromJSON(github.run_number) }}`: the workflow ran
///   ([probe file][number-input-given-from-json-of-github-run-number],
///   [run][number-input-given-from-json-of-github-run-number-run])
///
/// [number-input-given-a-formatted-word]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-number-input-given-a-formatted-word.yml
/// [number-input-given-a-formatted-word-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514285
/// [number-input-given-expression-true]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-number-input-given-expression-true.yml
/// [number-input-given-expression-true-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514122
/// [number-input-given-expression-string-five]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-number-input-given-expression-string-five.yml
/// [number-input-given-expression-string-five-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514152
/// [boolean-input-given-expression-one]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-boolean-input-given-expression-one.yml
/// [boolean-input-given-expression-one-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514272
/// [boolean-input-given-expression-string-true]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-boolean-input-given-expression-string-true.yml
/// [boolean-input-given-expression-string-true-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514215
/// [number-input-given-github-run-number]: https://github.com/kjanat/action-ref-lab/blob/3ae08ade2d1417f35e3a02b9b28a6f1c61ba1d1a/.github/workflows/probe-number-input-given-github-run-number.yml
/// [number-input-given-github-run-number-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48147929962
/// [string-input-given-expression-five]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-string-input-given-expression-five.yml
/// [string-input-given-expression-five-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514188
/// [string-input-given-expression-true]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-string-input-given-expression-true.yml
/// [string-input-given-expression-true-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514176
/// [number-input-given-from-json-of-github-run-number]: https://github.com/kjanat/action-ref-lab/blob/3ae08ade2d1417f35e3a02b9b28a6f1c61ba1d1a/.github/workflows/probe-number-input-given-from-json-of-github-run-number.yml
/// [number-input-given-from-json-of-github-run-number-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48147929923
fn expression_type_converts_to_input_type(
    value_type: &ValueType,
    input_type: WorkflowCallInputType,
) -> bool {
    match (input_type, value_type) {
        (_, ValueType::Any)
        | (WorkflowCallInputType::Number, ValueType::Number)
        | (WorkflowCallInputType::Boolean, ValueType::Boolean)
        | (
            WorkflowCallInputType::String,
            ValueType::String | ValueType::Number | ValueType::Boolean | ValueType::Null,
        ) => true,
        (
            WorkflowCallInputType::Number,
            ValueType::Null
            | ValueType::Boolean
            | ValueType::String
            | ValueType::Array(_)
            | ValueType::Object(_),
        )
        | (
            WorkflowCallInputType::Boolean,
            ValueType::Null
            | ValueType::Number
            | ValueType::String
            | ValueType::Array(_)
            | ValueType::Object(_),
        )
        | (WorkflowCallInputType::String, ValueType::Array(_) | ValueType::Object(_)) => false,
    }
}

fn check_expression_input_types(
    context: &RuleContext<'_, ReusableWorkflowCall>,
    report: &mut Reporter,
    uses: &Spanned<String>,
    contract: &CallableContract<'_>,
    supplied: &[ExpressionInputValue<'_>],
) {
    for supplied in supplied {
        let Some(input_type) = contract
            .inputs
            .iter()
            .find(|input| equals_ordinal_ignore_case(&input.name.value, &supplied.name.value))
            .and_then(|input| input.input_type)
        else {
            continue;
        };
        if !expression_type_converts_to_input_type(&supplied.value_type, input_type) {
            let statement = DiagnosticWording::stating(format!(
                "value of input \"{}\" must be {}, the type reusable workflow \"{}\" declares for it, \
                 and this ${{{{ }}}} yields a value of type {}",
                supplied.name.value,
                expected_value_of_input_type(input_type),
                uses.value,
                supplied.value_type
            ));
            let (wording, fix) = match (&supplied.value_type, input_type) {
                (
                    ValueType::String,
                    WorkflowCallInputType::Number | WorkflowCallInputType::Boolean,
                ) => (
                    statement
                        .with_help("wrap the expression in fromJSON(...) to read the text as JSON"),
                    expression_wrapped_in_function_fix(context, supplied.expression, "fromJSON"),
                ),
                _ => (statement, None),
            };
            report_with_fix_when_available(
                report,
                &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
                supplied.expression.delimited_span,
                wording,
                fix,
            );
        }
    }
}

fn supplied_parameters<Value>(mapping: Option<&TemplatedMapping<Value>>) -> SuppliedParameters<'_> {
    let mut supplied = SuppliedParameters {
        names: Vec::new(),
        every_name_is_literal: true,
    };
    for entry in mapping.iter().flat_map(|mapping| &mapping.entries) {
        match entry {
            TemplatedMappingEntry::Named { name, .. } => supplied.names.push(name),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                supplied.every_name_is_literal = false;
            }
        }
    }
    supplied
}

fn check_parameters(
    context: &RuleContext<'_, ReusableWorkflowCall>,
    report: &mut Reporter,
    uses: &Spanned<String>,
    kind: ParameterKind,
    declared: &[DeclaredParameter<'_>],
    supplied: &SuppliedParameters<'_>,
) {
    let noun = kind.noun();
    let workflow = &uses.value;
    if supplied.every_name_is_literal {
        for parameter in declared.iter().filter(|parameter| parameter.required) {
            let is_supplied = supplied
                .names
                .iter()
                .any(|name| equals_ordinal_ignore_case(&name.value, parameter.name));
            if !is_supplied {
                report.report(
                    kind.missing_code(),
                    uses.span,
                    DiagnosticWording::stating(format!(
                        "{noun} \"{}\" is required by reusable workflow \"{workflow}\"",
                        parameter.name
                    ))
                    .with_help(kind.how_to_supply()),
                );
            }
        }
    }
    let mut declared_names: Vec<&str> = declared.iter().map(|parameter| parameter.name).collect();
    declared_names.sort_by(|left, right| compare_ordinal_ignore_case(left, right));
    let declared_list = match declared_names.as_slice() {
        [] => format!("it declares no {noun}s"),
        names => format!(
            "it declares {}",
            names
                .iter()
                .map(|name| format!("\"{name}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    let declared_names_not_supplied: Vec<&str> = declared_names
        .iter()
        .copied()
        .filter(|declared| {
            !supplied
                .names
                .iter()
                .any(|name| equals_ordinal_ignore_case(declared, &name.value))
        })
        .collect();
    for name in &supplied.names {
        let is_declared = declared_names
            .iter()
            .any(|declared| equals_ordinal_ignore_case(declared, &name.value));
        if !is_declared {
            report_with_fix_when_available(
                report,
                kind.undeclared_code(),
                name.span,
                DiagnosticWording::stating(format!(
                    "{noun} \"{}\" is not declared by reusable workflow \"{workflow}\"",
                    name.value
                ))
                .with_help(declared_list.as_str()),
                close_spelling_rename(
                    context,
                    name.span,
                    &name.value,
                    declared_names_not_supplied.iter().copied(),
                ),
            );
        }
    }
}

fn check_cache_mode_ceiling(
    report: &mut Reporter,
    uses: &Spanned<String>,
    allowed: CacheMode,
    called_through: &[UsesLocation],
    called: &Workflow,
) {
    let granted = cache_access(allowed);
    for job in called.jobs.iter().flat_map(|jobs| &jobs.jobs) {
        let Some(requested) = job.cache_mode.as_ref().or(called.cache_mode.as_ref()) else {
            continue;
        };
        let wanted = cache_access(requested.value);
        if (wanted.reads && !granted.reads) || (wanted.writes && !granted.writes) {
            report.report_through_calls(
                &CALLED_WORKFLOW_REQUESTS_MORE_CACHE_ACCESS,
                uses.span,
                called_through,
                DiagnosticWording::stating(format!(
                    "reusable workflow \"{}\" sets cache-mode \"{}\" on its job \"{}\", more cache access than cache-mode \"{}\" of this job",
                    uses.value,
                    cache_mode_spelling(requested.value),
                    job.id.value,
                    cache_mode_spelling(allowed)
                ))
                .with_help(format!(
                    "lower the cache-mode of job \"{}\", or raise the cache-mode of this job",
                    job.id.value
                )),
            );
        }
    }
}

/// GitHub fails a call whose callee job asks for more permissions than an intermediate workflow
/// grants.
///
/// - permissions through an intermediate workflow: the run failed at startup
///   ([probe file][permissions-through-intermediate], [run][permissions-through-intermediate-run])
///
/// [permissions-through-intermediate]: https://github.com/kjanat/action-ref-lab/blob/b8b4ea1051569d9e5c3905215f5d4342c7aaa678/.github/workflows/probe-permissions-through-intermediate.yml
/// [permissions-through-intermediate-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48126721520
fn check_permissions(
    report: &mut Reporter,
    uses: &Spanned<String>,
    allowed: &Permissions,
    called: &Workflow,
) {
    let root = called
        .permissions
        .iter()
        .map(|requested| ("the workflow".to_owned(), requested));
    let jobs = called
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter_map(|job| {
            job.permissions
                .as_ref()
                .map(|requested| (format!("its job \"{}\"", job.id.value), requested))
        });
    for (requester, requested) in root.chain(jobs) {
        let violations: Vec<String> = all_permission_scopes()
            .filter_map(|(scope, name)| {
                let wanted = access_of(requested, scope);
                let granted = access_of(allowed, scope);
                (wanted > granted)
                    .then(|| format!("{name}: {} (allowed {})", wanted.name(), granted.name()))
            })
            .collect();
        if violations.is_empty() {
            continue;
        }
        report.report(
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
            uses.span,
            format!(
                "reusable workflow \"{}\" fails to start: {requester} requests {}, more than this \
                 job grants",
                uses.value,
                violations.join(", ")
            ),
        );
    }
}
