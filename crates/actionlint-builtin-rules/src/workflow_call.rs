use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::ValuesByName;
use actionlint_github_actions_expressions::runner_values::compare_ordinal_ignore_case;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::CacheModeGrant;
use actionlint_project_model::CallableInterface;
use actionlint_project_model::DocumentId;
use actionlint_project_model::PermissionGrant;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::ReadingsByKey;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::typed_expressions::ExpressionInputValue;
use actionlint_project_model::workflow_call_configuration;
use actionlint_project_model::workflow_call_sites_of;
use actionlint_rule_analysis::rule_interface::LoadRejection;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::JobCacheMode;
use actionlint_rule_analysis::subjects::ReusableWorkflowCall;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallView;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallee;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::CacheMode;
use actionlint_workflow_documents::model::CalledWorkflowSecrets;
use actionlint_workflow_documents::model::Permissions;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMapping;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::UsesSpecification;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model::WorkflowCallInputType;

use crate::cache_operation::cache_access;
use crate::cache_operation::cache_mode_spelling;
use crate::expression_rule_support::quoted_short_visible_text;
use crate::permission_levels::access_of;
use crate::permission_levels::all_permission_scopes;
use crate::source_text_edits::UnknownKeysOfOneMapping;
use crate::source_text_edits::expression_wrapped_in_function_fix;
use crate::source_text_edits::report_with_fix_when_available;
use crate::suspicious_expression_support::value_kind_in_words;
use crate::workflow_call_interface::expected_value_of_input_type;
use crate::workflow_call_interface::literal_matches_input_type;
use crate::yaml_syntax_problem_wording::yaml_syntax_problem_wording;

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
pub const REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED: RuleCode =
    RuleCode::new("required-input-not-supplied", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const INPUT_NOT_DECLARED_BY_WORKFLOW: RuleCode =
    RuleCode::new("input-not-declared-by-workflow", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE: RuleCode =
    RuleCode::new("input-value-does-not-match-input-type", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// GitHub starts a call whose `number` input gets a plain number past the range of a double, and
/// the called job takes a runner and never runs a step.
///
/// ```yaml
/// with:
///   n: 999…  # 400 nines
/// ```
///
/// Run 50150877100 cancelled the called job at the time limit of its runner.
pub const NUMBER_INPUT_VALUE_PAST_THE_RANGE_OF_A_DOUBLE: RuleCode = RuleCode::new(
    "number-input-value-past-the-range-of-a-double",
    Severity::Error,
);

pub const REQUIRED_SECRET_NOT_SUPPLIED: RuleCode =
    RuleCode::new("required-secret-not-supplied", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const SECRET_NOT_DECLARED_BY_WORKFLOW: RuleCode =
    RuleCode::new("secret-not-declared-by-workflow", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS: RuleCode =
    RuleCode::new("called-workflow-requests-more-permissions", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

/// GitHub fails the run at startup when a called job asks for more cache access than the caller
/// grants, also through a nested call, such as a `cache-mode: read` caller that calls a job with
/// `cache-mode: write`.
pub const CALLED_WORKFLOW_REQUESTS_MORE_CACHE_ACCESS: RuleCode = RuleCode::new(
    "called-workflow-requests-more-cache-access",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const REUSABLE_WORKFLOW_FILE_NOT_FOUND: RuleCode =
    RuleCode::new("reusable-workflow-file-not-found", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER: RuleCode = RuleCode::new(
    "called-workflow-lacks-workflow-call-trigger",
    Severity::Error,
)
.rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub rejects a workflow that calls a workflow file with a YAML syntax error, and names the
/// line of the `uses`.
///
/// ```yaml
/// steps:
///   - run: echo [unclosed
///     name: {
/// ```
///
/// GitHub said "error parsing called workflow" and "You have an error in your yaml syntax".
pub const CALLED_WORKFLOW_HAS_YAML_SYNTAX_ERROR: RuleCode =
    RuleCode::new("called-workflow-has-yaml-syntax-error", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub rejects a workflow that calls an empty workflow file, and names the line of the `uses`
/// with "error parsing called workflow" and "No event triggers defined in `on`".
pub const CALLED_FILE_HOLDS_NO_WORKFLOW: RuleCode =
    RuleCode::new("called-file-holds-no-workflow", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub rejects a workflow that calls a workflow file it fails to load, and names the line of
/// the `uses`: runs 49587896510 and 49587896691.
///
/// ```yaml
/// on:
///   workflow_call:
///     inputs:
///       name:
///         type: text
/// ```
pub const CALLED_WORKFLOW_FAILS_TO_LOAD: RuleCode =
    RuleCode::new("called-workflow-fails-to-load", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const REUSABLE_WORKFLOW_CALL_CYCLE: RuleCode =
    RuleCode::new("reusable-workflow-call-cycle", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// A top-level workflow can nest ten calls, and GitHub rejects the eleventh at load.
pub const MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS: usize = 10;

pub const REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY: RuleCode =
    RuleCode::new("reusable-workflow-nested-too-deeply", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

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

    fn missing_wording(self, workflow: &str, name: &str) -> DiagnosticWording {
        match self {
            Self::Input => DiagnosticWording::stating(format!(
                "workflow \"{workflow}\" needs input \"{name}\""
            )),
            Self::Secret => DiagnosticWording::stating(format!(
                "workflow \"{workflow}\" needs secret \"{name}\""
            ))
            .with_help(format!(
                "add {name} under secrets, or pass every secret with \"secrets: inherit\""
            )),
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

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workflow-call",
        "Check the reusable workflow a job calls and the inputs, secrets and \
                      permissions the job passes to it",
        &[
            &REQUIRED_WORKFLOW_INPUT_NOT_SUPPLIED,
            &INPUT_NOT_DECLARED_BY_WORKFLOW,
            &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
            &NUMBER_INPUT_VALUE_PAST_THE_RANGE_OF_A_DOUBLE,
            &REQUIRED_SECRET_NOT_SUPPLIED,
            &SECRET_NOT_DECLARED_BY_WORKFLOW,
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
            &CALLED_WORKFLOW_REQUESTS_MORE_CACHE_ACCESS,
            &REUSABLE_WORKFLOW_FILE_NOT_FOUND,
            &CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER,
            &CALLED_WORKFLOW_HAS_YAML_SYNTAX_ERROR,
            &CALLED_FILE_HOLDS_NO_WORKFLOW,
            &CALLED_WORKFLOW_FAILS_TO_LOAD,
            &REUSABLE_WORKFLOW_CALL_CYCLE,
            &REUSABLE_WORKFLOW_NESTED_TOO_DEEPLY,
        ],
    )
    .reading_the_load_rejections_that_other_rules_report();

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
                    "workflows call each other {nested_calls} levels deep here, GitHub allows {MAXIMUM_NESTED_REUSABLE_WORKFLOW_CALLS}"
                ),
            );
        }
        let callee = context.callee();
        if let ReusableWorkflowCallee::Callable { document, .. }
        | ReusableWorkflowCallee::LacksWorkflowCallTrigger { document }
        | ReusableWorkflowCallee::FileHoldsNoWorkflow { document }
        | ReusableWorkflowCallee::FileFailsToLoad { document } = callee
            && report_yaml_syntax_error_of_called_workflow(report, uses, document)
        {
            return;
        }
        let (called, trigger, calls_back_into_caller) = match callee {
            ReusableWorkflowCallee::Callable {
                document,
                workflow,
                trigger,
                calls_back_into_caller,
            } => {
                report_load_failure_of_called_workflow(context, report, uses, document);
                (workflow, trigger, calls_back_into_caller)
            }
            ReusableWorkflowCallee::FileFailsToLoad { document } => {
                report_load_failure_of_called_workflow(context, report, uses, document);
                return;
            }
            ReusableWorkflowCallee::FileHoldsNoWorkflow { .. } => {
                report.report(
                    &CALLED_FILE_HOLDS_NO_WORKFLOW,
                    uses.span,
                    DiagnosticWording::stating(format!("\"{}\" isn't a workflow", uses.value))
                        .with_help("it needs an on.workflow_call trigger and jobs"),
                );
                return;
            }
            ReusableWorkflowCallee::LocalWorkflowFileMissing => {
                // GitHub rejects a workflow that calls a missing workflow file at load.
                report.report(
                    &REUSABLE_WORKFLOW_FILE_NOT_FOUND,
                    uses.span,
                    missing_workflow_statement(uses),
                );
                return;
            }
            ReusableWorkflowCallee::LacksWorkflowCallTrigger { .. } => {
                // GitHub rejects a workflow at load when it calls a workflow without the
                // workflow_call trigger, such as one triggered by push only.
                report.report(
                    &CALLED_WORKFLOW_LACKS_WORKFLOW_CALL_TRIGGER,
                    uses.span,
                    missing_trigger_statement(uses),
                );
                return;
            }
            ReusableWorkflowCallee::Unavailable(_) | ReusableWorkflowCallee::Unresolved => return,
        };
        if calls_back_into_caller {
            // GitHub rejects a push-triggered workflow in a loop of workflow calls at load.
            report.report(
                &REUSABLE_WORKFLOW_CALL_CYCLE,
                uses.span,
                cycle_statement(uses),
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
        let interface = trigger.interface();
        check_input_types(context, report, &interface, subject.call.inputs.as_ref());
        check_expression_input_types(
            context,
            report,
            &interface,
            &subject.expression_input_values,
        );
        let inputs: Vec<DeclaredParameter<'_>> = interface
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
            subject.uses,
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
        let secrets: Vec<DeclaredParameter<'_>> = interface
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
            subject.uses,
            ParameterKind::Secret,
            &secrets,
            &passed,
        );
    }
}

fn report_yaml_syntax_error_of_called_workflow(
    report: &mut Reporter,
    uses: &Spanned<String>,
    document: &ProjectDocument,
) -> bool {
    let Some(rejection) = yaml_syntax_rejection_of(document) else {
        return false;
    };
    report_a_rejected_called_workflow(
        report,
        &CALLED_WORKFLOW_HAS_YAML_SYNTAX_ERROR,
        uses,
        rejection,
    );
    true
}

fn yaml_syntax_rejection_of(document: &ProjectDocument) -> Option<LoadRejection> {
    let error = document.first_yaml_syntax_problem_that_github_rejects()?;
    Some(LoadRejection {
        location: Location {
            source: document.id().source(),
            span: error.span,
        },
        message: yaml_syntax_problem_wording(&error.kind)
            .1
            .statement()
            .to_owned(),
    })
}

/// The finding that a rule reports at the rejection itself takes the place of this one.
fn report_a_rejected_called_workflow(
    report: &mut Reporter,
    code: &'static RuleCode,
    uses: &Spanned<String>,
    rejection: LoadRejection,
) {
    report.report_for_a_rejected_called_file(
        code,
        uses.span,
        rejection.location,
        DiagnosticWording::stating(format!("workflow \"{}\" can't start", uses.value))
            .with_cause(rejection.message),
    );
}

#[derive(Debug)]
enum LoadOfCalledWorkflow {
    Loads,
    ReturnsToTheCallingWorkflow,
    EntersALoopOfWorkflowCallsBelowTheCallingWorkflow,
    FailsToLoad(LoadRejection),
}

struct LoadFailureWalk {
    workflows_on_the_active_call_path: Vec<DocumentId>,
    workflows_that_load_without_a_failure: BTreeSet<DocumentId>,
}

impl LoadFailureWalk {
    fn from_calling_workflow(calling_workflow: DocumentId) -> Self {
        Self {
            workflows_on_the_active_call_path: vec![calling_workflow],
            workflows_that_load_without_a_failure: BTreeSet::new(),
        }
    }
}

/// Whether each workflow that the jobs of one calling workflow call loads. The jobs that call the
/// same workflow share its answer.
struct LoadsOfCalledWorkflows {
    walk: RefCell<LoadFailureWalk>,
    by_called_workflow: ReadingsByKey<DocumentId, LoadOfCalledWorkflow>,
}

impl LoadsOfCalledWorkflows {
    /// Every job of a workflow gets the same answers.
    fn of(context: &RuleContext<'_, ReusableWorkflowCall>) -> Rc<Self> {
        let calling_workflow = context.scope().document.id();
        context.shared_reading(calling_workflow, || Self {
            walk: RefCell::new(LoadFailureWalk::from_calling_workflow(calling_workflow)),
            by_called_workflow: ReadingsByKey::default(),
        })
    }

    fn load_of(
        &self,
        document: &ProjectDocument,
        project: &Project,
        first_load_rejection_in: &impl Fn(&ProjectDocument) -> Option<LoadRejection>,
    ) -> Rc<LoadOfCalledWorkflow> {
        self.by_called_workflow.get_or_read(document.id(), || {
            load_of_called_workflow(
                project,
                first_load_rejection_in,
                document,
                &mut self.walk.borrow_mut(),
            )
        })
    }
}

fn load_of_called_workflow(
    project: &Project,
    first_load_rejection_in: &impl Fn(&ProjectDocument) -> Option<LoadRejection>,
    document: &ProjectDocument,
    walk: &mut LoadFailureWalk,
) -> LoadOfCalledWorkflow {
    if walk
        .workflows_that_load_without_a_failure
        .contains(&document.id())
    {
        return LoadOfCalledWorkflow::Loads;
    }
    match walk
        .workflows_on_the_active_call_path
        .iter()
        .position(|on_the_path| *on_the_path == document.id())
    {
        Some(0) => return LoadOfCalledWorkflow::ReturnsToTheCallingWorkflow,
        Some(_) => return LoadOfCalledWorkflow::EntersALoopOfWorkflowCallsBelowTheCallingWorkflow,
        None => {}
    }
    if let Some(rejection) =
        yaml_syntax_rejection_of(document).or_else(|| first_load_rejection_in(document))
    {
        return LoadOfCalledWorkflow::FailsToLoad(rejection);
    }
    walk.workflows_on_the_active_call_path.push(document.id());
    let rejection = workflow_call_sites_of(document)
        .into_iter()
        .find_map(|call| {
            let uses = &call.uses.text;
            let rejected_at_the_call = |message| {
                Some(LoadRejection {
                    location: Location {
                        source: document.id().source(),
                        span: uses.span,
                    },
                    message,
                })
            };
            match project.uses_resolution(call.site_id()) {
                Some(UsesResolution::LocalWorkflowFileMissing) => {
                    rejected_at_the_call(missing_workflow_statement(uses))
                }
                Some(UsesResolution::ReusableWorkflow(nested)) => {
                    let nested = project.document(nested)?;
                    let load =
                        load_of_called_workflow(project, first_load_rejection_in, nested, walk);
                    let lacks_the_trigger = nested
                        .workflow()
                        .is_none_or(|workflow| workflow_call_configuration(workflow).is_none());
                    match load {
                        LoadOfCalledWorkflow::FailsToLoad(rejection) => Some(rejection),
                        LoadOfCalledWorkflow::EntersALoopOfWorkflowCallsBelowTheCallingWorkflow => {
                            rejected_at_the_call(cycle_statement(uses))
                        }
                        LoadOfCalledWorkflow::Loads
                        | LoadOfCalledWorkflow::ReturnsToTheCallingWorkflow
                            if lacks_the_trigger =>
                        {
                            rejected_at_the_call(missing_trigger_statement(uses))
                        }
                        LoadOfCalledWorkflow::Loads
                        | LoadOfCalledWorkflow::ReturnsToTheCallingWorkflow => None,
                    }
                }
                Some(UsesResolution::Action(_) | UsesResolution::DependsOnCallerCheckout)
                | None => None,
            }
        });
    walk.workflows_on_the_active_call_path.pop();
    match rejection {
        Some(rejection) => LoadOfCalledWorkflow::FailsToLoad(rejection),
        None => {
            walk.workflows_that_load_without_a_failure
                .insert(document.id());
            LoadOfCalledWorkflow::Loads
        }
    }
}

fn missing_workflow_statement(uses: &Spanned<String>) -> String {
    format!("workflow \"{}\" doesn't exist", uses.value)
}

fn missing_trigger_statement(uses: &Spanned<String>) -> String {
    format!("workflow \"{}\" has no workflow_call trigger", uses.value)
}

fn cycle_statement(uses: &Spanned<String>) -> String {
    format!(
        "workflow \"{}\" ends up calling this workflow again",
        uses.value
    )
}

fn report_load_failure_of_called_workflow(
    context: &RuleContext<'_, ReusableWorkflowCall>,
    report: &mut Reporter,
    uses: &Spanned<String>,
    document: &ProjectDocument,
) {
    let load =
        LoadsOfCalledWorkflows::of(context).load_of(document, context.project(), &|document| {
            context.first_load_rejection_that_another_rule_reports_in(document)
        });
    if let LoadOfCalledWorkflow::FailsToLoad(rejection) = load.as_ref() {
        report_a_rejected_called_workflow(
            report,
            &CALLED_WORKFLOW_FAILS_TO_LOAD,
            uses,
            rejection.clone(),
        );
    }
}

/// GitHub fails a call that passes a word or an empty value to a number or boolean input.
/// It passes null, ~ or an empty value to a string input as an empty string.
///
/// ```yaml
/// with:
///   timeout: bananas
///   verbose: yes
/// ```
///
/// Each of these values failed the run at startup, and so did `verbose: 'foo!'` and an empty
/// `timeout:` or `verbose:`. `label: null`, `label: ~` and an empty `label:` ran.
fn check_input_types(
    context: &RuleContext<'_, ReusableWorkflowCall>,
    report: &mut Reporter,
    interface: &CallableInterface<'_>,
    supplied: Option<&TemplatedMapping<Templated<ScalarValue>>>,
) {
    let input_types = input_types_by_name(interface);
    for entry in supplied.iter().flat_map(|mapping| &mapping.entries) {
        let TemplatedMappingEntry::Named {
            name,
            value: Templated::Literal(value),
        } = entry
        else {
            continue;
        };
        let Some(input_type) = input_types.first(&name.value).copied().flatten() else {
            continue;
        };
        if !literal_matches_input_type(input_type, &value.value) {
            report.report(
                &INPUT_VALUE_DOES_NOT_MATCH_INPUT_TYPE,
                value.span,
                format!(
                    "input \"{}\" must be {}{}",
                    name.value,
                    expected_value_of_input_type(input_type),
                    context
                        .scope()
                        .document
                        .source()
                        .slice(value.span)
                        .map(str::trim)
                        .filter(|text| !text.is_empty())
                        .and_then(quoted_short_visible_text)
                        .map_or_else(String::new, |text| format!(", this is {text}"))
                ),
            );
        } else if let ScalarValue::Number(number) = value.value
            && number.is_infinite()
            && context
                .scope()
                .document
                .source()
                .slice(value.span)
                .is_some_and(|text| text.bytes().any(|byte| byte.is_ascii_digit()))
        {
            report.report(
                &NUMBER_INPUT_VALUE_PAST_THE_RANGE_OF_A_DOUBLE,
                value.span,
                DiagnosticWording::stating(format!(
                    "input \"{}\" gets a number that is too big, so the called job never starts its steps",
                    name.value
                )),
            );
        }
    }
}

/// GitHub fails a call whose expression gives a string or a boolean to a number input, or a number
/// or a string to a boolean input.
/// It passes a number or a boolean to a string input as text, and `fromJSON` turns a context string
/// into a number.
///
/// - `qty: ${{ true }}`, `qty: ${{ github.run_number }}` and `flag: ${{ 1 }}`: the run failed
///   before any job ran
/// - `qty: ${{ '5' }}` and `flag: ${{ 'true' }}`: the run failed at startup
/// - `label: ${{ 5 }}` and `qty: ${{ fromJSON(github.run_number) }}`: the workflow ran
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

fn input_types_by_name(
    interface: &CallableInterface<'_>,
) -> ValuesByName<Option<WorkflowCallInputType>> {
    interface
        .inputs
        .iter()
        .map(|input| (input.name.value.as_str(), input.input_type))
        .collect()
}

fn check_expression_input_types(
    context: &RuleContext<'_, ReusableWorkflowCall>,
    report: &mut Reporter,
    interface: &CallableInterface<'_>,
    supplied: &[ExpressionInputValue<'_>],
) {
    let input_types = input_types_by_name(interface);
    for supplied in supplied {
        let Some(input_type) = input_types.first(&supplied.name.value).copied().flatten() else {
            continue;
        };
        if !expression_type_converts_to_input_type(&supplied.value_type, input_type) {
            let statement = DiagnosticWording::stating(format!(
                "input \"{}\" must be {}, this is {}",
                supplied.name.value,
                expected_value_of_input_type(input_type),
                value_kind_in_words(&supplied.value_type)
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
    uses: &UsesSpecification,
    kind: ParameterKind,
    declared: &[DeclaredParameter<'_>],
    supplied: &SuppliedParameters<'_>,
) {
    let noun = kind.noun();
    let workflow = &uses.text.value;
    let supplied_by_name: ValuesByName<()> = supplied
        .names
        .iter()
        .map(|name| name.value.as_str())
        .collect();
    if supplied.every_name_is_literal {
        for parameter in declared.iter().filter(|parameter| parameter.required) {
            if !supplied_by_name.holds(parameter.name) {
                report.report(
                    kind.missing_code(),
                    uses.occurrence_span(),
                    kind.missing_wording(workflow, parameter.name),
                );
            }
        }
    }
    let declared_by_name: ValuesByName<()> =
        declared.iter().map(|parameter| parameter.name).collect();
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
        .filter(|declared| !supplied_by_name.holds(declared))
        .collect();
    let undeclared: Vec<(Span, &str)> = supplied
        .names
        .iter()
        .filter(|name| !declared_by_name.holds(&name.value))
        .map(|name| (name.span, name.value.as_str()))
        .collect();
    let undeclared_names = UnknownKeysOfOneMapping::new(
        undeclared.iter().map(|&(_, name)| name),
        declared_names_not_supplied,
    );
    for &(span, name) in &undeclared {
        report_with_fix_when_available(
            report,
            kind.undeclared_code(),
            span,
            DiagnosticWording::stating(format!("workflow \"{workflow}\" has no {noun} \"{name}\""))
                .with_help(declared_list.as_str()),
            undeclared_names.close_spelling_rename(context, span, name),
        );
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
                    "Job \"{}\" in \"{}\" sets cache-mode: {}, but the calling job only allows cache-mode: {}",
                    job.id.value,
                    uses.value,
                    cache_mode_spelling(requested.value),
                    cache_mode_spelling(allowed)
                )),
            );
        }
    }
}

/// GitHub fails the run at startup when a callee job asks for more permissions than an
/// intermediate workflow grants.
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
                (wanted > granted).then(|| {
                    format!(
                        "{name}: {} where this job allows {}",
                        wanted.name(),
                        granted.name()
                    )
                })
            })
            .collect();
        if violations.is_empty() {
            continue;
        }
        report.report(
            &CALLED_WORKFLOW_REQUESTS_MORE_PERMISSIONS,
            uses.span,
            format!(
                "workflow \"{}\" can't start, {requester} wants {}",
                uses.value,
                violations.join(", ")
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use actionlint_project_model::DocumentRole;
    use actionlint_project_model::ProjectBuilder;
    use actionlint_workflow_documents::model::DocumentKind;

    use super::*;
    use crate::readings_of_each_occurrence::readings_of_each_occurrence;

    #[test]
    fn the_jobs_that_call_one_workflow_share_the_answer_whether_it_loads() {
        let mut builder = ProjectBuilder::new();
        let [calling, called] = [
            (
                ".github/workflows/ci.yml",
                include_str!("fixtures/three-calls-of-one-workflow-workflow.yml"),
            ),
            (
                ".github/workflows/called.yml",
                include_str!(
                    "fixtures/called-workflow-with-a-call-of-a-missing-workflow-workflow.yml"
                ),
            ),
        ]
        .map(|(name, text)| {
            builder
                .add_document(
                    name,
                    text,
                    DocumentKind::Workflow,
                    DocumentRole::WorkflowInWorkflowsDirectory,
                )
                .unwrap()
        });
        let sites: Vec<_> = builder
            .uses_sites()
            .iter()
            .map(|site| (site.id, site.specification.text.value.clone()))
            .collect();
        for (site, uses) in sites {
            let resolution = match uses.as_str() {
                "./.github/workflows/called.yml" => UsesResolution::ReusableWorkflow(called),
                "./.github/workflows/missing.yml" => UsesResolution::LocalWorkflowFileMissing,
                _ => UsesResolution::DependsOnCallerCheckout,
            };
            builder.resolve_uses(site, resolution).unwrap();
        }
        let project = builder.build();
        let calls = workflow_call_sites_of(project.document(calling).unwrap());
        let read_workflows = Cell::new(0);
        let loads = readings_of_each_occurrence(&project, LoadsOfCalledWorkflows::of);
        similar_asserts::assert_eq!(
            actual: loads.iter().map(|of_a_job| Rc::ptr_eq(&loads[0], of_a_job)).collect::<Vec<_>>(),
            expected: [true, true, true, false],
            "three jobs call from one workflow and one from another"
        );
        let answers: Vec<Rc<LoadOfCalledWorkflow>> = calls
            .iter()
            .map(|_| {
                loads[0].load_of(project.document(called).unwrap(), &project, &|_| {
                    read_workflows.set(read_workflows.get() + 1);
                    None
                })
            })
            .collect();
        let rejections: Vec<(&str, &str)> = answers
            .iter()
            .filter_map(|answer| match answer.as_ref() {
                LoadOfCalledWorkflow::FailsToLoad(rejection) => Some((
                    project
                        .source(rejection.location.source)?
                        .slice(rejection.location.span)?,
                    rejection.message.as_str(),
                )),
                LoadOfCalledWorkflow::Loads
                | LoadOfCalledWorkflow::ReturnsToTheCallingWorkflow
                | LoadOfCalledWorkflow::EntersALoopOfWorkflowCallsBelowTheCallingWorkflow => None,
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: rejections,
            expected: [(
                "./.github/workflows/missing.yml",
                r#"workflow "./.github/workflows/missing.yml" doesn't exist"#
            ); 3]
        );
        similar_asserts::assert_eq!(actual: read_workflows.get(), expected: 1);
        similar_asserts::assert_eq!(
            actual: [1, 2].map(|call| Rc::ptr_eq(&answers[0], &answers[call])),
            expected: [true, true]
        );
    }
}
