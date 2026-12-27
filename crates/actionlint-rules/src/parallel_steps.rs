use std::cell::OnceCell;

use crate::source_text_edits::close_spelling_rename;
use crate::source_text_edits::rename_to_close_spelling;
use crate::source_text_edits::report_with_fix_when_available;
use actionlint_diagnostic::CloseSpelling;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_diagnostic::SpellingCandidates;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Job;
use actionlint_source_text::ValuesByKey;
use actionlint_workflow_documents::model::Job as JobDeclaration;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::ParallelSteps as ParallelGroup;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceItem;
use actionlint_workflow_documents::model::StepSequenceItems;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::WaitAllValue;
use actionlint_workflow_documents::model::steps_in_sequence;

pub struct ParallelSteps;

/// GitHub runs a parallel group with a `background` step, and both steps succeed.
///
/// ```yaml
/// - parallel:
///     - run: echo first
///       background: true
///     - run: echo second
/// ```
pub const BACKGROUND_INSIDE_PARALLEL_GROUP: RuleCode =
    RuleCode::new("background-inside-parallel-group", Severity::Information)
        .reporting_text_without_effect();

pub const WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP: RuleCode =
    RuleCode::new("wait-or-cancel-inside-parallel-group", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const NESTED_PARALLEL_GROUP: RuleCode = RuleCode::new("nested-parallel-group", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const WAIT_ALL_SET_TO_FALSE: RuleCode = RuleCode::new("wait-all-set-to-false", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const REFERENCE_TO_RESERVED_STEP_ID: RuleCode =
    RuleCode::new("reference-to-reserved-step-id", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const STEP_REFERENCES_ITSELF: RuleCode =
    RuleCode::new("step-references-itself", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const REFERENCE_TO_UNKNOWN_STEP: RuleCode =
    RuleCode::new("reference-to-unknown-step", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

/// GitHub loads a `wait` whose target matches an earlier step ID only in another case, and the
/// wait returns at once without waiting for that step: run 49961001182.
///
/// ```yaml
/// - id: checkout
///   run: sleep 5
///   background: true
/// - wait: CHECKOUT
/// ```
pub const REFERENCE_TO_STEP_NOT_IN_BACKGROUND: RuleCode =
    RuleCode::new("reference-to-step-not-in-background", Severity::Warning);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceKind {
    Wait,
    Cancel,
}

/// The `wait` or `cancel` value under check, as the step writes it.
#[derive(Clone, Copy)]
struct StepReference<'project> {
    kind: ReferenceKind,
    target: &'project Spanned<String>,
    stands_in_a_list: bool,
}

impl StepReference<'_> {
    fn correction_to(&self, id: &str) -> String {
        if self.stands_in_a_list {
            format!("change \"{}\" to \"{id}\"", self.target.value)
        } else {
            format!("use {}: {id}", self.kind.key())
        }
    }

    fn removal(&self) -> String {
        let key = self.kind.key();
        if self.stands_in_a_list {
            format!("remove \"{}\" from {key}", self.target.value)
        } else {
            format!("remove the {key} step")
        }
    }

    fn does_nothing(&self) -> String {
        format!("{}: {} does nothing", self.kind.key(), self.target.value)
    }

    /// How to correct a reference to a step that starts later.
    fn wording_for_a_later_step(&self, later: StepWithAnId<'_>) -> String {
        let key = self.kind.key();
        let id = later.id;
        let mut corrections = match later.execution {
            Execution::InBackground => vec![format!("Move the {key} step below id: {id}")],
            Execution::InSequence => vec![
                format!("Move the {key} step below id: {id}"),
                "add background: true to that step".to_owned(),
            ],
            Execution::WithItsParallelGroup => {
                return format!(
                    "id: {id} is in a later parallel group, and the job already waits for that group. {}",
                    in_upper_case_first(&self.removal())
                );
            }
        };
        if id != self.target.value {
            corrections.push(self.correction_to(id));
        }
        joined_with_and(&corrections)
    }
}

fn in_upper_case_first(text: &str) -> String {
    let mut characters = text.chars();
    characters.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_ascii_uppercase(), characters.as_str())
    })
}

fn joined_with_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [before @ .., last] => format!("{} and {last}", before.join(", ")),
    }
}

impl ReferenceKind {
    fn verb(self) -> &'static str {
        match self {
            Self::Wait => "wait for",
            Self::Cancel => "cancel",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Wait => "wait",
            Self::Cancel => "cancel",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Execution {
    InBackground,
    InSequence,
    WithItsParallelGroup,
}

#[derive(Clone, Copy)]
struct StepWithAnId<'project> {
    id: &'project str,
    execution: Execution,
}

struct StepsOfTheJob<'project> {
    job_id: &'project str,
    items: &'project [StepSequenceItem],
    ids_of_background_steps: OnceCell<SpellingCandidates<&'project str>>,
    earlier_by_lowercase_id: ValuesByKey<String, StepWithAnId<'project>>,
}

impl<'project> StepsOfTheJob<'project> {
    fn new(job_id: &'project str, items: &'project [StepSequenceItem]) -> Self {
        Self {
            job_id,
            items,
            ids_of_background_steps: OnceCell::new(),
            earlier_by_lowercase_id: ValuesByKey::default(),
        }
    }

    /// The step whose id is `name` in any case, wherever it stands in the job.
    fn step_with_the_id(&self, name: &str) -> Option<StepWithAnId<'project>> {
        self.items.iter().find_map(|item| {
            let (steps, execution) = match item {
                StepSequenceItem::Step(step) => (vec![&**step], execution_of(step)),
                StepSequenceItem::Parallel(group) => (
                    steps_in_sequence(StepSequenceItems::WithParallelGroups(&group.steps)),
                    Execution::WithItsParallelGroup,
                ),
            };
            steps
                .into_iter()
                .filter_map(|step| step.id.as_ref())
                .find(|id| id.value.eq_ignore_ascii_case(name))
                .map(|id| StepWithAnId {
                    id: &id.value,
                    execution,
                })
        })
    }

    fn add_earlier_step(&mut self, step: &'project Step, execution: Execution) {
        let Some(id) = &step.id else {
            return;
        };
        self.earlier_by_lowercase_id.add(
            id.value.to_ascii_lowercase(),
            StepWithAnId {
                id: &id.value,
                execution,
            },
        );
    }

    /// The id of an earlier background step that is the only close spelling of `name`.
    fn earlier_background_step_spelled_like(&self, name: &str) -> Option<CloseSpelling<'_>> {
        self.ids_of_background_steps
            .get_or_init(|| {
                SpellingCandidates::new(self.items.iter().filter_map(|item| match item {
                    StepSequenceItem::Step(step)
                        if execution_of(step) == Execution::InBackground =>
                    {
                        step.id.as_ref().map(|id| id.value.as_str())
                    }
                    StepSequenceItem::Step(_) | StepSequenceItem::Parallel(_) => None,
                }))
            })
            .single_close_spelling_among(name, |id| {
                self.latest_with_id_in_any_case(id)
                    .any(|earlier| earlier.id == id && earlier.execution == Execution::InBackground)
            })
    }

    /// The earlier steps whose id is `name` in any case, the last one first.
    fn latest_with_id_in_any_case(
        &self,
        name: &str,
    ) -> impl Iterator<Item = &StepWithAnId<'project>> {
        self.earlier_by_lowercase_id
            .all(&name.to_ascii_lowercase())
            .iter()
            .rev()
    }
}

impl Rule for ParallelSteps {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "parallel-steps",
        "Validate background steps, their wait and cancel references, and parallel step groups",
        &[
            &BACKGROUND_INSIDE_PARALLEL_GROUP,
            &WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP,
            &NESTED_PARALLEL_GROUP,
            &WAIT_ALL_SET_TO_FALSE,
            &REFERENCE_TO_RESERVED_STEP_ID,
            &STEP_REFERENCES_ITSELF,
            &REFERENCE_TO_UNKNOWN_STEP,
            &REFERENCE_TO_STEP_NOT_IN_BACKGROUND,
        ],
    );

    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let JobKind::StepRunning(job) = &subject.kind else {
            return;
        };
        let Some(steps) = &job.steps else {
            return;
        };
        check_sequence(context, &subject.id.value, &steps.items, report);
    }
}

fn check_sequence(
    context: &RuleContext<'_, Job>,
    job_id: &str,
    items: &[StepSequenceItem],
    report: &mut Reporter,
) {
    let mut steps = StepsOfTheJob::new(job_id, items);
    for item in items {
        match item {
            StepSequenceItem::Step(step) => {
                check_step_references(context, step, &steps, report);
                steps.add_earlier_step(step, execution_of(step));
            }
            StepSequenceItem::Parallel(group) => {
                check_group(group, report);
                add_children_of_group(group, &mut steps);
            }
        }
    }
}

/// A step after a parallel group runs once every child has finished.
///
/// ```yaml
/// - parallel:
///     - id: inner
///       run: sleep 10
/// - wait: inner
/// ```
///
/// GitHub ran `wait: inner` after the group, and it returned at once: run 49962079822. `cancel:
/// inner` cancelled nothing: run 49962079790.
fn add_children_of_group<'model>(group: &'model ParallelGroup, steps: &mut StepsOfTheJob<'model>) {
    for child in &group.steps {
        match child {
            StepSequenceItem::Step(step) => {
                steps.add_earlier_step(step, Execution::WithItsParallelGroup)
            }
            StepSequenceItem::Parallel(nested) => add_children_of_group(nested, steps),
        }
    }
}

fn execution_of(step: &Step) -> Execution {
    let background = match &step.execution {
        StepExecution::RunScript(run) => run.background.as_ref(),
        StepExecution::UsesAction(uses) => uses.background.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    };
    if background.is_some_and(|background| background.value) {
        Execution::InBackground
    } else {
        Execution::InSequence
    }
}

fn check_step_references(
    context: &RuleContext<'_, Job>,
    step: &Step,
    steps: &StepsOfTheJob<'_>,
    report: &mut Reporter,
) {
    match &step.execution {
        StepExecution::WaitForBackgroundSteps(wait) => {
            if let Some(Templated::Literal(targets)) = &wait.step_ids {
                for target in &targets.value {
                    let reference = StepReference {
                        kind: ReferenceKind::Wait,
                        target,
                        stands_in_a_list: targets.value.len() > 1,
                    };
                    check_reference(context, reference, step, steps, report);
                }
            }
        }
        StepExecution::CancelBackgroundStep(cancel) => {
            if let Some(Templated::Literal(target)) = &cancel.step_id {
                let reference = StepReference {
                    kind: ReferenceKind::Cancel,
                    target,
                    stands_in_a_list: false,
                };
                check_reference(context, reference, step, steps, report);
            }
        }
        StepExecution::WaitForAllBackgroundSteps(wait_all) => {
            // The workflow parser rejects false.
            //
            // - [`steps.ts`, line 293][wait-all-false]
            //
            // [wait-all-false]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/steps.ts#L293
            if let Some(value) = &wait_all.value
                && value.value == WaitAllValue::Boolean(false)
            {
                report.report(
                    &WAIT_ALL_SET_TO_FALSE,
                    value.span,
                    "wait-all can't be false, use true or leave it empty",
                );
            }
        }
        StepExecution::RunScript(_)
        | StepExecution::UsesAction(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => {}
    }
}

/// The order of these checks follows `validateTargetStepId`.
///
/// - [`steps.ts`, line 299][validate-target-step-id]
///
/// [validate-target-step-id]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/steps.ts#L299
fn check_reference(
    context: &RuleContext<'_, Job>,
    reference: StepReference<'_>,
    step: &Step,
    steps: &StepsOfTheJob<'_>,
    report: &mut Reporter,
) {
    let StepReference { kind, target, .. } = reference;
    let key = kind.key();
    let verb = kind.verb();
    let name = &target.value;
    if name.starts_with("__") {
        report.report(
            &REFERENCE_TO_RESERVED_STEP_ID,
            target.span,
            format!("{key} can't use \"{name}\", ids starting with \"__\" are reserved"),
        );
        return;
    }
    if step
        .id
        .as_ref()
        .is_some_and(|own| own.value.eq_ignore_ascii_case(name))
    {
        report.report(
            &STEP_REFERENCES_ITSELF,
            target.span,
            format!("step \"{name}\" can't {verb} itself"),
        );
        return;
    }
    let named_step = steps
        .latest_with_id_in_any_case(name)
        .find(|earlier| earlier.id == name)
        .or_else(|| steps.latest_with_id_in_any_case(name).next())
        .copied();
    let Some(StepWithAnId { id, execution }) = named_step else {
        report_a_reference_without_an_earlier_step(context, reference, steps, report);
        return;
    };
    // The runner ignores a target without a background task.
    //
    // - `wait`: [`BackgroundStepCoordinator.cs`, lines 312 to 314][wait-target]
    // - `cancel`: [`BackgroundStepCoordinator.cs`, lines 287 to 289][cancel-target]
    //
    // [wait-target]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/BackgroundStepCoordinator.cs#L312-L314
    // [cancel-target]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/BackgroundStepCoordinator.cs#L287-L289
    let (statement, fix) = match execution {
        Execution::InBackground if id == name => return,
        Execution::InBackground => (
            format!(
                "{key}: {name} doesn't {verb} id: {id}, because the case differs. {}",
                in_upper_case_first(&reference.correction_to(id))
            ),
            close_spelling_rename(context, target.span, name, [id]).map(|fix| ProposedFix {
                applicability: FixApplicability::NeedsReview,
                ..fix
            }),
        ),
        Execution::InSequence => (
            format!(
                "{}, because id: {id} has already finished. Add background: true to that step or {}",
                reference.does_nothing(),
                reference.removal()
            ),
            None,
        ),
        Execution::WithItsParallelGroup => (
            format!(
                "{}, because the parallel group with id: {id} has already finished. {}",
                reference.does_nothing(),
                in_upper_case_first(&reference.removal())
            ),
            None,
        ),
    };
    report_with_fix_when_available(
        report,
        &REFERENCE_TO_STEP_NOT_IN_BACKGROUND,
        target.span,
        statement,
        fix,
    );
}

fn report_a_reference_without_an_earlier_step(
    context: &RuleContext<'_, Job>,
    reference: StepReference<'_>,
    steps: &StepsOfTheJob<'_>,
    report: &mut Reporter,
) {
    let target = reference.target;
    let name = &target.value;
    let job_id = steps.job_id;
    let (statement, fix) = if let Some(later) = steps.step_with_the_id(name) {
        (reference.wording_for_a_later_step(later), None)
    } else if let Some(close) = steps.earlier_background_step_spelled_like(name) {
        let suggestion = if reference.stands_in_a_list {
            format!("\"{}\"", close.candidate)
        } else {
            format!("{}: {}", reference.kind.key(), close.candidate)
        };
        (
            format!("Did you mean {suggestion}? Job \"{job_id}\" has no step with id: {name}"),
            rename_to_close_spelling(context, target.span, name, close),
        )
    } else {
        (
            format!("Job \"{job_id}\" has no step with id: {name}"),
            None,
        )
    };
    report_with_fix_when_available(
        report,
        &REFERENCE_TO_UNKNOWN_STEP,
        target.span,
        statement,
        fix,
    );
}

/// The workflow parser rejects these children.
///
/// - [`steps.ts`, lines 194 to 213][parallel-children]
///
/// [parallel-children]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/steps.ts#L194-L213
fn check_group(group: &ParallelGroup, report: &mut Reporter) {
    for child in &group.steps {
        let step = match child {
            StepSequenceItem::Step(step) => step,
            StepSequenceItem::Parallel(nested) => {
                report.report(
                    &NESTED_PARALLEL_GROUP,
                    nested.span,
                    "parallel groups can't be nested",
                );
                check_group(nested, report);
                continue;
            }
        };
        let background = match &step.execution {
            StepExecution::RunScript(run) => run.background.as_ref(),
            StepExecution::UsesAction(uses) => uses.background.as_ref(),
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => None,
        };
        if let Some(background) = background {
            report.report(
                &BACKGROUND_INSIDE_PARALLEL_GROUP,
                background.span,
                "steps in a parallel group already run in the background",
            );
        }
        let key = match &step.execution {
            StepExecution::WaitForBackgroundSteps(_) => "wait",
            StepExecution::WaitForAllBackgroundSteps(_) => "wait-all",
            StepExecution::CancelBackgroundStep(_) => "cancel",
            StepExecution::RunScript(_)
            | StepExecution::UsesAction(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => continue,
        };
        report.report(
            &WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP,
            step.span,
            format!("a {key} step can't be in a parallel group"),
        );
    }
}
