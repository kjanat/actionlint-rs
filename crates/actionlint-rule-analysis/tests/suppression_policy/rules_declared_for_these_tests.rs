use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::SubjectView;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_rule_analysis::subjects::Job;
use actionlint_rule_analysis::subjects::ReusableWorkflowCall;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallView;
use actionlint_rule_analysis::subjects::ReusableWorkflowCallee;
use actionlint_rule_analysis::subjects::Step;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_rule_analysis::subjects::WorkflowFile;
use actionlint_workflow_documents::model::Job as JobDeclaration;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Step as StepDeclaration;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model::Workflow;

/// One rule per kind of place that the suppression policy treats in its own way: a job, a step,
/// an expression, and the two call sites whose callee can be unavailable.
pub fn rules_declared_for_these_tests() -> RuleSet {
    RuleSet::new()
        .with_rule(JobIdCheck)
        .unwrap()
        .with_rule(StepIdCheck)
        .unwrap()
        .with_rule(ExpressionCheck)
        .unwrap()
        .with_rule(ActionCallCheck)
        .unwrap()
        .with_rule(WorkflowCallCheck)
        .unwrap()
        .with_rule(GroupedJobCheck)
        .unwrap()
}

fn is_an_unexpected_id(id: &str) -> bool {
    id.contains('.') || !id.starts_with(|first: char| first.is_ascii_alphabetic())
}

const UNEXPECTED_JOB_ID: RuleCode = RuleCode::new("unexpected-job-id", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

const RESERVED_JOB_ID: RuleCode = RuleCode::new("reserved-job-id", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

struct JobIdCheck;

impl Rule for JobIdCheck {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "job-id-check",
        "test rule",
        &[&UNEXPECTED_JOB_ID, &RESERVED_JOB_ID],
    );

    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        _context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let id = &subject.id;
        if id.value.starts_with("__") {
            report.report(&RESERVED_JOB_ID, id.span, "reserved job id");
        } else if is_an_unexpected_id(&id.value) {
            report.report(&UNEXPECTED_JOB_ID, id.span, "unexpected job id");
        }
    }
}

const GROUPED_JOB: RuleCode = RuleCode::new("grouped-job", Severity::Warning);

/// Reports the jobs whose ID starts with `grouped` as one finding on the triggers. In a workflow
/// with the name `invalid fix` that finding has a fix without an edit.
struct GroupedJobCheck;

impl Rule for GroupedJobCheck {
    type Subject = WorkflowFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("grouped-job-check", "test rule", &[&GROUPED_JOB]);

    fn check<'project>(
        &self,
        subject: &&'project Workflow,
        _context: &RuleContext<'project, WorkflowFile>,
        report: &mut Reporter,
    ) {
        let grouped: Vec<&JobDeclaration> = subject
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .filter(|job| job.id.value.starts_with("grouped"))
            .collect();
        let Some(triggers) = subject.triggers.as_ref().filter(|_| !grouped.is_empty()) else {
            return;
        };
        let has_an_invalid_fix = subject
            .name
            .as_ref()
            .is_some_and(|name| name.value == "invalid fix");
        report.report_as_one_finding(
            |report| {
                for job in &grouped {
                    report.report(&GROUPED_JOB, job.id.span, "grouped job");
                }
            },
            |report| {
                if has_an_invalid_fix {
                    let fix = ProposedFix {
                        title: "Change nothing".to_owned(),
                        applicability: FixApplicability::Safe,
                        edits: Vec::new(),
                    };
                    report.report_with_fix(&GROUPED_JOB, triggers.span, "grouped jobs", fix);
                } else {
                    report.report(&GROUPED_JOB, triggers.span, "grouped jobs");
                }
            },
        );
    }
}

const UNEXPECTED_STEP_ID: RuleCode = RuleCode::new("unexpected-step-id", Severity::Information);

struct StepIdCheck;

impl Rule for StepIdCheck {
    type Subject = Step;

    const METADATA: RuleMetadata =
        RuleMetadata::new("step-id-check", "test rule", &[&UNEXPECTED_STEP_ID]);

    fn check<'project>(
        &self,
        subject: &&'project StepDeclaration,
        _context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        if let Some(id) = &subject.id
            && is_an_unexpected_id(&id.value)
        {
            report.report(&UNEXPECTED_STEP_ID, id.span, "unexpected step id");
        }
    }
}

const UNKNOWN_PROPERTY: RuleCode = RuleCode::new("unknown-property", Severity::Error);

const EXPRESSION_AS_TIMEOUT: RuleCode = RuleCode::new("expression-as-timeout", Severity::Error);

struct ExpressionCheck;

impl Rule for ExpressionCheck {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "expression-check",
        "test rule",
        &[&UNKNOWN_PROPERTY, &EXPRESSION_AS_TIMEOUT],
    );

    fn check<'project>(
        &self,
        subject: &SubjectView<'project, Expression>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let span = subject.expression.delimited_span;
        if subject.expression.text.contains("github.nope") {
            report.report(&UNKNOWN_PROPERTY, span, "unknown property");
        }
        let reading = if subject.site == ExpressionSite::JobTimeoutMinutes {
            GithubReading::Rejected(GithubRejection::WhereGithubEvaluatesThePlace)
        } else if subject.site == ExpressionSite::JobStepTimeoutMinutes {
            GithubReading::AcceptedAndIgnored
        } else {
            return;
        };
        report.report_github_reading(
            &EXPRESSION_AS_TIMEOUT,
            span,
            reading,
            "expression as timeout",
        );
    }
}

const CONTAINER_IMAGE: RuleCode = RuleCode::new("container-image", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

const LOCAL_ACTION: RuleCode = RuleCode::new("local-action", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

struct ActionCallCheck;

impl Rule for ActionCallCheck {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-call-check",
        "test rule",
        &[&CONTAINER_IMAGE, &LOCAL_ACTION],
    );

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        if let Resolution::Unavailable(_) = context.callee() {
            return;
        }
        let span = subject.uses.text.span;
        match &subject.uses.reference {
            UsesReference::ContainerImage { .. } => {
                report.report(&CONTAINER_IMAGE, span, "container image");
            }
            UsesReference::Workspace { .. } => {
                report.report(&LOCAL_ACTION, span, "local action");
            }
            UsesReference::Repository(_)
            | UsesReference::UnresolvableRepository(_)
            | UsesReference::SelfRepository { .. }
            | UsesReference::Unknown(_) => {}
        }
    }
}

const TEXT_INPUT_VALUE: RuleCode = RuleCode::new("text-input-value", Severity::Error)
    .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

struct WorkflowCallCheck;

impl Rule for WorkflowCallCheck {
    type Subject = ReusableWorkflowCall;

    const METADATA: RuleMetadata =
        RuleMetadata::new("workflow-call-check", "test rule", &[&TEXT_INPUT_VALUE]);

    fn check<'project>(
        &self,
        subject: &ReusableWorkflowCallView<'project>,
        context: &RuleContext<'project, ReusableWorkflowCall>,
        report: &mut Reporter,
    ) {
        if let ReusableWorkflowCallee::Unavailable(_) = context.callee() {
            return;
        }
        for entry in subject
            .call
            .inputs
            .iter()
            .flat_map(|inputs| &inputs.entries)
        {
            if let TemplatedMappingEntry::Named {
                value: Templated::Literal(value),
                ..
            } = entry
                && let ScalarValue::String(_) = value.value
            {
                report.report(&TEXT_INPUT_VALUE, value.span, "text input value");
            }
        }
    }
}
