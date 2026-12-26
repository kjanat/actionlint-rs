use std::cell::OnceCell;

use crate::source_text_edits::{rename_to_close_spelling, report_with_fix_when_available};
use actionlint_diagnostic::{
    CloseSpelling, DiagnosticWording, DistinctValues, GithubRejection, Severity, SpellingCandidates,
};
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::Job;
use actionlint_source_text::ValuesByKey;
use actionlint_workflow_documents::model::{
    Job as JobDeclaration, JobKind, ParallelSteps as ParallelGroup, Spanned, Step, StepExecution,
    StepSequenceItem, StepSequenceItems, Templated, WaitAllValue, steps_in_sequence,
};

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
struct EarlierStep<'project> {
    id: &'project str,
    execution: Execution,
}

struct StepsOfTheJob<'project> {
    items: &'project [StepSequenceItem],
    lowercase_ids: DistinctValues<String>,
    ids_of_background_steps: OnceCell<SpellingCandidates<&'project str>>,
    earlier_by_lowercase_id: ValuesByKey<String, EarlierStep<'project>>,
}

impl<'project> StepsOfTheJob<'project> {
    fn new(items: &'project [StepSequenceItem]) -> Self {
        Self {
            items,
            lowercase_ids: steps_in_sequence(StepSequenceItems::WithParallelGroups(items))
                .into_iter()
                .filter_map(|step| step.id.as_ref())
                .map(|id| id.value.to_ascii_lowercase())
                .collect(),
            ids_of_background_steps: OnceCell::new(),
            earlier_by_lowercase_id: ValuesByKey::default(),
        }
    }

    fn hold_the_id(&self, name: &str) -> bool {
        self.lowercase_ids.contains(&name.to_ascii_lowercase())
    }

    fn add_earlier_step(&mut self, step: &'project Step, execution: Execution) {
        let Some(id) = &step.id else {
            return;
        };
        self.earlier_by_lowercase_id.add(
            id.value.to_ascii_lowercase(),
            EarlierStep {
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
    ) -> impl Iterator<Item = &EarlierStep<'project>> {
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
        check_sequence(context, &steps.items, report);
    }
}

fn check_sequence(
    context: &RuleContext<'_, Job>,
    items: &[StepSequenceItem],
    report: &mut Reporter,
) {
    let mut steps = StepsOfTheJob::new(items);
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
                    check_reference(context, ReferenceKind::Wait, target, step, steps, report);
                }
            }
        }
        StepExecution::CancelBackgroundStep(cancel) => {
            if let Some(Templated::Literal(target)) = &cancel.step_id {
                check_reference(context, ReferenceKind::Cancel, target, step, steps, report);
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
    kind: ReferenceKind,
    target: &Spanned<String>,
    step: &Step,
    steps: &StepsOfTheJob<'_>,
    report: &mut Reporter,
) {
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
    let written_in_another_case = steps
        .latest_with_id_in_any_case(name)
        .find(|earlier| earlier.id != name);
    let written_in_this_case = steps
        .latest_with_id_in_any_case(name)
        .find(|earlier| earlier.id == name);
    match written_in_this_case {
        None if let Some(EarlierStep { id, .. }) = written_in_another_case => report.report(
            &REFERENCE_TO_STEP_NOT_IN_BACKGROUND,
            target.span,
            DiagnosticWording::stating(format!(
                "no earlier step has the id \"{name}\", but one has \"{id}\""
            )),
        ),
        None => {
            let rename = if steps.hold_the_id(name) {
                None
            } else {
                steps
                    .earlier_background_step_spelled_like(name)
                    .and_then(|close| rename_to_close_spelling(context, target.span, name, close))
            };
            report_with_fix_when_available(
                report,
                &REFERENCE_TO_UNKNOWN_STEP,
                target.span,
                format!("no earlier step has the id \"{name}\""),
                rename,
            );
        }
        // The runner ignores a target without a background task.
        //
        // - `wait`: [`BackgroundStepCoordinator.cs`, lines 312 to 314][wait-target]
        // - `cancel`: [`BackgroundStepCoordinator.cs`, lines 287 to 289][cancel-target]
        //
        // [wait-target]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/BackgroundStepCoordinator.cs#L312-L314
        // [cancel-target]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/BackgroundStepCoordinator.cs#L287-L289
        Some(EarlierStep {
            execution: Execution::InSequence,
            ..
        }) => report.report(
            &REFERENCE_TO_STEP_NOT_IN_BACKGROUND,
            target.span,
            DiagnosticWording::stating(format!(
                "step \"{name}\" doesn't run in the background, so there is nothing to {verb}"
            ))
            .with_help(format!("set background: true on step \"{name}\"")),
        ),
        Some(EarlierStep {
            execution: Execution::WithItsParallelGroup,
            ..
        }) => report.report(
            &REFERENCE_TO_STEP_NOT_IN_BACKGROUND,
            target.span,
            format!(
                "the parallel group of step \"{name}\" is already done here, so there is nothing to {verb}"
            ),
        ),
        Some(EarlierStep {
            execution: Execution::InBackground,
            ..
        }) => {}
    }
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
