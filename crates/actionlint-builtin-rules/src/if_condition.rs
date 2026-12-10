use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{ConstantValue, evaluate_constant};
use actionlint_github_runner_compatibility::is_truthy;
use actionlint_rule_api::{
    Condition, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RunEffectEvidence,
};
use actionlint_semantic_facts::ConditionOccurrence;
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    Condition as ConditionValue, EmbeddedExpression, InterpolatedSegment, Templated,
};

use crate::github_probe_runs;

pub struct IfCondition;

pub const TEXT_AROUND_EXPRESSION: RuleCode = RuleCode {
    name: "text-around-expression",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const CONSTANT_TRUE_CONDITION: RuleCode = RuleCode {
    name: "constant-true-condition",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const CONSTANT_FALSE_CONDITION: RuleCode = RuleCode {
    name: "constant-false-condition",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::DOCKER_ACTION_CALL_IN_SKIPPED_JOB_PROBE,
                github_probe_runs::DOCKER_ACTION_CALL_IN_SKIPPED_STEP_PROBE,
            ],
        },
    ),
};

impl Rule for IfCondition {
    type Subject = Condition;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "if-cond",
        description: "Report conditions that always evaluate to true or false",
        codes: &[
            &TEXT_AROUND_EXPRESSION,
            &CONSTANT_TRUE_CONDITION,
            &CONSTANT_FALSE_CONDITION,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &ConditionOccurrence<'project>,
        _context: &RuleContext<'project, Condition>,
        report: &mut Reporter,
    ) {
        match subject.condition {
            ConditionValue::Templated(Templated::Interpolated(text)) => {
                let has_text_outside = text.segments.iter().any(|segment| match segment {
                    InterpolatedSegment::Text(text) => !text.value.is_empty(),
                    InterpolatedSegment::Expression(_) => false,
                });
                if has_text_outside {
                    report.report(
                        &TEXT_AROUND_EXPRESSION,
                        text.span,
                        DiagnosticWording::stating(
                            "the condition is always true because text outside ${{ }} turns it into a non-empty string",
                        )
                        .with_help("put the whole condition inside ${{ }}"),
                    );
                }
            }
            ConditionValue::Templated(Templated::SingleExpression(expression))
            | ConditionValue::Implicit(expression) => {
                report_constant(expression, report);
            }
            ConditionValue::Templated(Templated::Literal(text)) => {
                report_constant_value(!text.value.is_empty(), text.span, report);
            }
            ConditionValue::Empty { .. } => {}
        }
    }
}

fn report_constant(expression: &EmbeddedExpression, report: &mut Reporter) {
    if !expression.syntax_errors.is_empty() {
        return;
    }
    if let ConstantValue::Known(value) = evaluate_constant(&expression.expression) {
        report_constant_value(is_truthy(&value), expression.delimited_span, report);
    }
}

fn report_constant_value(truthy: bool, span: Span, report: &mut Reporter) {
    if truthy {
        report.report(
            &CONSTANT_TRUE_CONDITION,
            span,
            DiagnosticWording::stating("the condition is always true").with_help("remove it"),
        );
    } else {
        report.report(
            &CONSTANT_FALSE_CONDITION,
            span,
            DiagnosticWording::stating(
                "the condition is always false, so what it guards never runs",
            ),
        );
    }
}
