use crate::github_probe_runs;
use crate::source_text_edits::{close_spelling_rename, report_with_fix_when_available};
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Job, ReportedTextTag, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_workflow_model::{
    Job as JobDeclaration, JobKind, ParallelSteps as ParallelGroup, Spanned, Step, StepExecution,
    StepSequenceItem, Templated, WaitAllValue,
};

pub struct ParallelSteps;

/// GitHub runs a parallel group with a `background` step, and both steps succeed.
///
/// - `background: true` in a parallel group: the workflow ran
///   ([probe file][background-inside-parallel-group], [run][background-inside-parallel-group-run])
///
/// [background-inside-parallel-group]: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-background-inside-parallel-group.yml
/// [background-inside-parallel-group-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48170481975
pub const BACKGROUND_INSIDE_PARALLEL_GROUP: RuleCode = RuleCode {
    name: "background-inside-parallel-group",
    default_severity: Severity::Information,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP: RuleCode = RuleCode {
    name: "wait-or-cancel-inside-parallel-group",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::CANCEL_INSIDE_PARALLEL_GROUP_PROBE,
                github_probe_runs::WAIT_INSIDE_PARALLEL_GROUP_PROBE,
            ],
        },
    ),
};

pub const NESTED_PARALLEL_GROUP: RuleCode = RuleCode {
    name: "nested-parallel-group",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::NESTED_PARALLEL_GROUP_PROBE],
        },
    ),
};

pub const WAIT_ALL_SET_TO_FALSE: RuleCode = RuleCode {
    name: "wait-all-set-to-false",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::WAIT_ALL_FALSE_PROBE],
        },
    ),
};

pub const REFERENCE_TO_RESERVED_STEP_ID: RuleCode = RuleCode {
    name: "reference-to-reserved-step-id",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::WAIT_ON_RESERVED_STEP_ID_PROBE],
        },
    ),
};

pub const STEP_REFERENCES_ITSELF: RuleCode = RuleCode {
    name: "step-references-itself",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::WAIT_ON_ITSELF_PROBE],
        },
    ),
};

pub const REFERENCE_TO_UNKNOWN_STEP: RuleCode = RuleCode {
    name: "reference-to-unknown-step",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::WAIT_ON_UNKNOWN_STEP_PROBE],
        },
    ),
};

pub const REFERENCE_TO_STEP_NOT_IN_BACKGROUND: RuleCode = RuleCode {
    name: "reference-to-step-not-in-background",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReferenceKind {
    Wait,
    Cancel,
}

impl ReferenceKind {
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
}

struct EarlierStep<'project> {
    id: &'project str,
    execution: Execution,
}

impl Rule for ParallelSteps {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "parallel-steps",
        description: "Validate background steps, their wait and cancel references, and parallel step groups",
        codes: &[
            &BACKGROUND_INSIDE_PARALLEL_GROUP,
            &WAIT_OR_CANCEL_INSIDE_PARALLEL_GROUP,
            &NESTED_PARALLEL_GROUP,
            &WAIT_ALL_SET_TO_FALSE,
            &REFERENCE_TO_RESERVED_STEP_ID,
            &STEP_REFERENCES_ITSELF,
            &REFERENCE_TO_UNKNOWN_STEP,
            &REFERENCE_TO_STEP_NOT_IN_BACKGROUND,
        ],
        code_families: &[],
    };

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
    let mut earlier: Vec<EarlierStep<'_>> = Vec::new();
    for item in items {
        match item {
            StepSequenceItem::Step(step) => {
                check_step_references(context, step, &earlier, report);
                if let Some(id) = &step.id {
                    earlier.push(EarlierStep {
                        id: &id.value,
                        execution: execution_of(step),
                    });
                }
            }
            StepSequenceItem::Parallel(group) => check_group(group, report),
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
    earlier: &[EarlierStep<'_>],
    report: &mut Reporter,
) {
    match &step.execution {
        StepExecution::WaitForBackgroundSteps(wait) => {
            if let Some(Templated::Literal(targets)) = &wait.step_ids {
                for target in &targets.value {
                    check_reference(context, ReferenceKind::Wait, target, step, earlier, report);
                }
            }
        }
        StepExecution::CancelBackgroundStep(cancel) => {
            if let Some(Templated::Literal(target)) = &cancel.step_id {
                check_reference(
                    context,
                    ReferenceKind::Cancel,
                    target,
                    step,
                    earlier,
                    report,
                );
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
                    "wait-all is false, and GitHub Actions accepts only true or an empty value",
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
    earlier: &[EarlierStep<'_>],
    report: &mut Reporter,
) {
    let key = kind.key();
    let name = &target.value;
    if name.starts_with("__") {
        report.report(
            &REFERENCE_TO_RESERVED_STEP_ID,
            target.span,
            format!(
                "{key} refers to \"{name}\", and GitHub Actions reserves step IDs that start with \"__\""
            ),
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
            format!("{key} refers to its own step \"{name}\", and GitHub Actions rejects that"),
        );
        return;
    }
    match earlier.iter().rev().find(|earlier| earlier.id == name) {
        None => {
            let earlier_background_steps = earlier
                .iter()
                .filter(|earlier| earlier.execution == Execution::InBackground)
                .map(|earlier| earlier.id);
            report_with_fix_when_available(
                report,
                &REFERENCE_TO_UNKNOWN_STEP,
                target.span,
                format!(
                    "{key} refers to \"{name}\", and no earlier step of this step list has that ID, so GitHub Actions rejects the workflow"
                ),
                close_spelling_rename(context, target.span, name, earlier_background_steps),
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
                "{key} refers to step \"{name}\", which does not run in the background, so the runner has nothing to {key}"
            ))
            .with_help("set background: true on that step"),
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
                    "a parallel group is nested in another parallel group, and GitHub Actions rejects nested groups",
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
                "background has no effect on a step in a parallel group, because GitHub Actions runs every step of the group in the background",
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
            format!("a {key} step is inside a parallel group, and GitHub Actions rejects it"),
        );
    }
}
