use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{ConstantValue, ExpressionSite, evaluate_constant};
use actionlint_github_runner_compatibility::LooseJsonValue;
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_semantic_facts::{ExpressionOccurrence, ExpressionPlacement};

use crate::github_probe_runs;

pub struct InsertedMapping;

/// GitHub loads an inserted mapping with an empty key and fails where it evaluates the env.
///
/// - workflow `env`: the job failed before its steps ran, and GitHub said "Unexpected value ''"
///   ([probe file][workflow-env], [run][workflow-env-run])
/// - job `env`: the job failed before its steps ran, and GitHub said "Unexpected value ''"
///   ([probe file][job-env], [run][job-env-run])
/// - step `env`: the step failed, and GitHub said "Unexpected value ''"
///   ([probe file][step-env], [run][step-env-run])
/// - job `env` with the key `A`: the workflow ran ([probe file][control], [run][control-run])
///
/// [workflow-env]: https://github.com/kjanat/action-ref-lab/blob/710867e949c53a4be9422d90a302bf08f3f1f057/.github/workflows/probe-insert-with-empty-key.yml
/// [workflow-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48311699329
/// [job-env]: https://github.com/kjanat/action-ref-lab/blob/ebd49028a3cf050282143658d522c355b572fc3f/.github/workflows/probe-empty-inserted-key-in-job-env.yml
/// [job-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326233042
/// [step-env]: https://github.com/kjanat/action-ref-lab/blob/ebd49028a3cf050282143658d522c355b572fc3f/.github/workflows/probe-empty-inserted-key-in-step-env.yml
/// [step-env-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326233111
/// [control]: https://github.com/kjanat/action-ref-lab/blob/ebd49028a3cf050282143658d522c355b572fc3f/.github/workflows/probe-control.yml
/// [control-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326232650
pub const EMPTY_KEY_IN_INSERTED_MAPPING: RuleCode = RuleCode {
    name: "empty-key-in-inserted-mapping",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::INSERT_WITH_EMPTY_KEY_PROBE,
                github_probe_runs::EMPTY_INSERTED_KEY_IN_JOB_ENV_PROBE,
                github_probe_runs::EMPTY_INSERTED_KEY_IN_STEP_ENV_PROBE,
            ],
        },
    ),
};

impl Rule for InsertedMapping {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "inserted-mapping",
        description: "Report the value of a ${{ insert }} key that GitHub cannot insert",
        codes: &[&EMPTY_KEY_IN_INSERTED_MAPPING],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        match subject.placement {
            ExpressionPlacement::InsertedMappingValue => {}
            ExpressionPlacement::WholeValue
            | ExpressionPlacement::PartOfInterpolatedText
            | ExpressionPlacement::ImplicitCondition
            | ExpressionPlacement::MappingKey => return,
        }
        let failure = if subject.site == ExpressionSite::WorkflowEnvironmentVariables
            || subject.site == ExpressionSite::JobEnvironmentVariables
        {
            "GitHub fails the job when it sets the job up"
        } else if subject.site == ExpressionSite::JobStepEnvironmentVariables {
            "GitHub fails the step"
        } else {
            return;
        };
        if !subject.expression.syntax_errors.is_empty() {
            return;
        }
        let ConstantValue::Known(LooseJsonValue::Object(entries)) =
            evaluate_constant(&subject.expression.expression)
        else {
            return;
        };
        if entries.contains_key("") {
            report.report(
                &EMPTY_KEY_IN_INSERTED_MAPPING,
                subject.expression.delimited_span,
                DiagnosticWording::stating(format!(
                    "the inserted mapping holds an empty key, and {failure}"
                ))
                .with_help("give every key of the inserted mapping a name"),
            );
        }
    }
}
