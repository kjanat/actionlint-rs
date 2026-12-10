use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_expression_semantics::{ConstantValue, evaluate_constant};
use actionlint_github_runner_compatibility::LooseJsonValue;
use actionlint_project_model::{ProjectDocument, UsesResolution, UsesSiteId};
use actionlint_rule_api::{
    DocumentFile, GithubRunEffect, ProposedFix, Reporter, Rule, RuleCode, RuleContext,
    RuleMetadata, RunEffectEvidence,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{
    ActionExecution, Container, Document, EmbeddedExpression, EnvironmentVariables, Job, JobKind,
    Matrix, RawValue, RawValueKind, ReusableWorkflowCallJob, Step, StepExecution, StepSequenceItem,
    Templated, TemplatedMappingEntry, TriggerConfiguration, WorkflowCallInputType,
};

use crate::github_probe_runs;
use crate::source_text_edits::{report_with_fix_when_available, verbatim_scalar_replacement};

pub struct NumericValues;

pub const MAX_PARALLEL_TRUNCATED: RuleCode = RuleCode {
    name: "truncated",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const MAX_PARALLEL_NOT_POSITIVE: RuleCode = RuleCode {
    name: "non-positive",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// GitHub loads `max-parallel` up to 2147483647 and rejects a larger value, an infinity and NaN.
///
/// - `2147483647`: the workflow ran ([probe file][largest-loaded], [run][largest-loaded-run])
/// - `2147483648`: GitHub rejected the workflow file at load
///   ([probe file][above-31-bits], [run][above-31-bits-run])
/// - `4294967295`: GitHub rejected the workflow file at load
///   ([probe file][largest-32-bit-value], [run][largest-32-bit-value-run])
/// - `-4294967296`: GitHub rejected the workflow file at load
///   ([probe file][negative-above-32-bits], [run][negative-above-32-bits-run])
/// - `-.inf`: GitHub rejected the workflow file at load
///   ([probe file][negative-infinity], [run][negative-infinity-run])
/// - `.nan`: GitHub rejected the workflow file at load
///   ([probe file][not-a-number], [run][not-a-number-run])
///
/// [largest-loaded]: https://github.com/kjanat/action-ref-lab/blob/c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201/.github/workflows/probe-control.yml
/// [largest-loaded-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326249637
/// [above-31-bits]: https://github.com/kjanat/action-ref-lab/blob/c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201/.github/workflows/probe-max-parallel-above-31-bits.yml
/// [above-31-bits-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326243455
/// [largest-32-bit-value]: https://github.com/kjanat/action-ref-lab/blob/c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201/.github/workflows/probe-max-parallel-largest-32-bit-value.yml
/// [largest-32-bit-value-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326246574
/// [negative-above-32-bits]: https://github.com/kjanat/action-ref-lab/blob/c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201/.github/workflows/probe-max-parallel-negative-above-32-bits.yml
/// [negative-above-32-bits-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326234283
/// [negative-infinity]: https://github.com/kjanat/action-ref-lab/blob/c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201/.github/workflows/probe-max-parallel-negative-infinity.yml
/// [negative-infinity-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326237300
/// [not-a-number]: https://github.com/kjanat/action-ref-lab/blob/c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201/.github/workflows/probe-max-parallel-not-a-number.yml
/// [not-a-number-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48326240551
pub const MAX_PARALLEL_OUT_OF_RANGE: RuleCode = RuleCode {
    name: "max-parallel-out-of-range",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::MAX_PARALLEL_ABOVE_32_BITS_PROBE,
                github_probe_runs::MAX_PARALLEL_HEXADECIMAL_ABOVE_32_BITS_PROBE,
                github_probe_runs::MAX_PARALLEL_INFINITY_PROBE,
                github_probe_runs::MAX_PARALLEL_ABOVE_31_BITS_PROBE,
                github_probe_runs::MAX_PARALLEL_LARGEST_32_BIT_VALUE_PROBE,
                github_probe_runs::MAX_PARALLEL_NEGATIVE_ABOVE_32_BITS_PROBE,
                github_probe_runs::MAX_PARALLEL_NEGATIVE_INFINITY_PROBE,
                github_probe_runs::MAX_PARALLEL_NOT_A_NUMBER_PROBE,
            ],
        },
    ),
};

pub const TRAILING_ZERO_FLOAT: RuleCode = RuleCode {
    name: "trailing-zero-float",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

const SIGNIFICANT_DIGITS: usize = 15;

const LARGEST_LOADED_MAX_PARALLEL: f64 = 2_147_483_647.0;

const NEGATIVE_MAX_PARALLEL_MEASURED_AS_REJECTED: f64 = -4_294_967_296.0;

enum MaxParallelGithubRejects {
    AboveTheLargestLoadedValue,
    NegativeBeyond32Bits,
    Infinite,
    NotANumber,
}

fn max_parallel_github_rejects(value: f64) -> Option<MaxParallelGithubRejects> {
    if value.is_nan() {
        Some(MaxParallelGithubRejects::NotANumber)
    } else if value.is_infinite() {
        Some(MaxParallelGithubRejects::Infinite)
    } else if value > LARGEST_LOADED_MAX_PARALLEL {
        Some(MaxParallelGithubRejects::AboveTheLargestLoadedValue)
    } else if value <= NEGATIVE_MAX_PARALLEL_MEASURED_AS_REJECTED {
        Some(MaxParallelGithubRejects::NegativeBeyond32Bits)
    } else {
        None
    }
}

impl Rule for NumericValues {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "numeric-values",
        description: "Report numbers that GitHub truncates or reads differently from their spelling",
        codes: &[
            &MAX_PARALLEL_TRUNCATED,
            &MAX_PARALLEL_NOT_POSITIVE,
            &MAX_PARALLEL_OUT_OF_RANGE,
            &TRAILING_ZERO_FLOAT,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        let mut walk = NumberWalk {
            document: subject,
            context,
            report,
        };
        match subject.model() {
            Some(Document::WorkflowFile(workflow)) => {
                walk.environment(workflow.environment_variables.as_ref());
                for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
                    walk.job(job);
                }
            }
            Some(Document::ActionManifestFile(manifest)) => {
                let steps = match manifest.runs.as_ref().map(|runs| &runs.execution) {
                    Some(ActionExecution::Composite(composite)) => composite.steps.as_ref(),
                    Some(
                        ActionExecution::JavaScript(_)
                        | ActionExecution::Container(_)
                        | ActionExecution::Plugin(_)
                        | ActionExecution::Undetermined,
                    )
                    | None => None,
                };
                for step in steps.iter().flat_map(|steps| &steps.value) {
                    walk.step(step);
                }
            }
            None => {}
        }
    }
}

struct NumberWalk<'walk, 'project> {
    document: &'project ProjectDocument,
    context: &'walk RuleContext<'project, DocumentFile>,
    report: &'walk mut Reporter,
}

impl NumberWalk<'_, '_> {
    fn job(&mut self, job: &Job) {
        if let Some(Templated::Literal(strategy)) = &job.strategy {
            match &strategy.value.max_parallel {
                Some(Templated::Literal(max_parallel)) => {
                    self.max_parallel(max_parallel.value, max_parallel.span);
                }
                Some(Templated::SingleExpression(expression)) => {
                    self.max_parallel_from_expression(expression);
                }
                Some(Templated::Interpolated(_)) | None => {}
            }
            if let Some(Templated::Literal(matrix)) = &strategy.value.matrix {
                self.matrix(&matrix.value);
            }
        }
        match &job.kind {
            JobKind::StepRunning(step_running) => {
                self.environment(step_running.environment_variables.as_ref());
                if let Some(container) = &step_running.container {
                    self.container(container);
                }
                if let Some(Templated::Literal(services)) = &step_running.services {
                    for entry in &services.value.entries {
                        if let TemplatedMappingEntry::Named { value, .. } = entry {
                            self.container(value);
                        }
                    }
                }
                for item in step_running.steps.iter().flat_map(|steps| &steps.items) {
                    self.step_item(item);
                }
            }
            JobKind::ReusableWorkflowCall(call) => self.reusable_workflow_inputs(call),
        }
    }

    /// The runner casts the number to `Int32` and ignores a value that is not positive.
    ///
    /// - the cast to `Int32`: [`WorkflowTemplateConverter.cs`, line 908][cast]
    /// - the positive check: [`WorkflowTemplateConverter.cs`, line 1026][positive]
    ///
    /// [cast]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L908
    /// [positive]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1026
    fn max_parallel(&mut self, value: f64, span: Span) {
        if let Some(rejected) = max_parallel_github_rejects(value) {
            let spelling = self.text(span).unwrap_or_default();
            let problem = match rejected {
                MaxParallelGithubRejects::AboveTheLargestLoadedValue => "is above 2147483647",
                MaxParallelGithubRejects::NegativeBeyond32Bits => "does not fit in 32 bits",
                MaxParallelGithubRejects::Infinite => "is infinite",
                MaxParallelGithubRejects::NotANumber => "is not a number",
            };
            self.report.report(
                &MAX_PARALLEL_OUT_OF_RANGE,
                span,
                DiagnosticWording::stating(format!(
                    "max-parallel {spelling} {problem}, and GitHub rejects the workflow file"
                ))
                .with_help("write a whole number from 1 to 2147483647"),
            );
            return;
        }
        let spelling = self.text(span).unwrap_or_default().to_owned();
        self.max_parallel_after_truncation(value, &spelling, span);
    }

    fn max_parallel_from_expression(&mut self, expression: &EmbeddedExpression) {
        if let ConstantValue::Known(LooseJsonValue::Number(value)) =
            evaluate_constant(&expression.expression)
        {
            self.max_parallel_after_truncation(
                value,
                &value.to_string(),
                expression.delimited_span,
            );
        }
    }

    fn max_parallel_after_truncation(&mut self, value: f64, spelling: &str, span: Span) {
        if !value.is_finite() {
            return;
        }
        let truncated = value.trunc();
        if truncated != value {
            self.report.report(
                &MAX_PARALLEL_TRUNCATED,
                span,
                format!("GitHub truncates max-parallel {spelling} to {truncated}"),
            );
        }
        if truncated <= 0.0 {
            self.report.report(
                &MAX_PARALLEL_NOT_POSITIVE,
                span,
                format!(
                    "max-parallel {truncated} is not greater than zero, so GitHub runs every combination at once"
                ),
            );
        }
    }

    fn container(&mut self, container: &Templated<Container>) {
        if let Templated::Literal(container) = container
            && let Container::Configured(configured) = &container.value
        {
            self.environment(configured.environment_variables.as_ref());
        }
    }

    fn matrix(&mut self, matrix: &Matrix) {
        for axis in &matrix.axes {
            if let TemplatedMappingEntry::Named {
                value: Templated::Literal(values),
                ..
            } = axis
            {
                for value in &values.value {
                    self.raw_value(value);
                }
            }
        }
        if let Some(Templated::Literal(combinations)) = &matrix.include {
            for combination in &combinations.value {
                if let Templated::Literal(combination) = combination {
                    for entry in &combination.value {
                        if let TemplatedMappingEntry::Named { value, .. } = entry {
                            self.raw_value(value);
                        }
                    }
                }
            }
        }
    }

    fn raw_value(&mut self, value: &RawValue) {
        match &value.kind {
            RawValueKind::Scalar(_) => self.scalar(value.span),
            RawValueKind::Sequence(items) => {
                for item in items {
                    self.raw_value(item);
                }
            }
            RawValueKind::Mapping(entries) => {
                for entry in entries {
                    self.raw_value(&entry.value);
                }
            }
            RawValueKind::SingleExpression(_)
            | RawValueKind::Interpolated(_)
            | RawValueKind::Unavailable => {}
        }
    }

    fn step_item(&mut self, item: &StepSequenceItem) {
        match item {
            StepSequenceItem::Step(step) => self.step(step),
            StepSequenceItem::Parallel(parallel) => {
                for step in &parallel.steps {
                    self.step_item(step);
                }
            }
        }
    }

    fn step(&mut self, step: &Step) {
        match &step.execution {
            StepExecution::RunScript(run) => {
                self.environment(run.environment_variables.as_ref());
            }
            StepExecution::UsesAction(uses_step) => {
                if let Some(Templated::Literal(inputs)) = &uses_step.inputs {
                    self.literal_entries(&inputs.value.entries);
                }
                self.environment(uses_step.environment_variables.as_ref());
            }
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => {}
        }
    }

    fn environment(&mut self, environment: Option<&Templated<EnvironmentVariables>>) {
        if let Some(Templated::Literal(environment)) = environment {
            self.literal_entries(&environment.value.entries);
        }
    }

    fn literal_entries<T>(&mut self, entries: &[TemplatedMappingEntry<Templated<T>>]) {
        for entry in entries {
            if let TemplatedMappingEntry::Named {
                value: Templated::Literal(value),
                ..
            } = entry
            {
                self.scalar(value.span);
            }
        }
    }

    /// A reusable workflow reads a number for a number input, so only string inputs keep the
    /// spelling, as `TrailingZeroFloatsInJob` checks.
    ///
    /// - [`numeric-values.go`, line 154][string-inputs]
    ///
    /// [string-inputs]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/numeric-values.go#L154
    fn reusable_workflow_inputs(&mut self, call: &ReusableWorkflowCallJob) {
        let (Some(uses), Some(inputs)) = (&call.uses, &call.inputs) else {
            return;
        };
        let project = self.context.project();
        let Some(UsesResolution::ReusableWorkflow(callee)) =
            project.uses_resolution(UsesSiteId::job(self.document.id(), uses))
        else {
            return;
        };
        let Some(callee) = project.document(callee).and_then(ProjectDocument::workflow) else {
            return;
        };
        let string_inputs: Vec<&str> = callee
            .triggers
            .iter()
            .flat_map(|triggers| &triggers.triggers)
            .filter_map(|trigger| match &trigger.configuration {
                TriggerConfiguration::WorkflowCall(call) => Some(call),
                TriggerConfiguration::Unconfigured
                | TriggerConfiguration::Unreadable
                | TriggerConfiguration::Webhook(_)
                | TriggerConfiguration::Schedule(_)
                | TriggerConfiguration::WorkflowDispatch(_)
                | TriggerConfiguration::RepositoryDispatch(_) => None,
            })
            .flat_map(|call| call.inputs.iter().flat_map(|section| &section.declarations))
            .filter(|input| {
                input
                    .input_type
                    .as_ref()
                    .is_some_and(|input_type| input_type.value == WorkflowCallInputType::String)
            })
            .map(|input| input.name.value.as_str())
            .collect();
        for entry in &inputs.entries {
            if let TemplatedMappingEntry::Named {
                name,
                value: Templated::Literal(value),
            } = entry
                && string_inputs
                    .iter()
                    .any(|input| input.eq_ignore_ascii_case(&name.value))
            {
                self.scalar(value.span);
            }
        }
    }

    fn text(&self, span: Span) -> Option<&str> {
        self.document.source().slice(span)
    }

    fn scalar(&mut self, span: Span) {
        let Some(span) = self.without_anchor(span) else {
            return;
        };
        let Some(spelling) = self.text(span) else {
            return;
        };
        if !is_plain_decimal_with_trailing_zero(spelling) || self.has_explicit_tag_or_quotes(span) {
            return;
        }
        let statement = match runner_number_text(spelling) {
            Some(read) => format!("YAML reads the unquoted {spelling} as the number {read}"),
            None => {
                format!("YAML reads the unquoted {spelling} as a number without its trailing zeros")
            }
        };
        let quoted = format!("\"{spelling}\"");
        let fix = verbatim_scalar_replacement(self.context, span, spelling, quoted).map(|edit| {
            ProposedFix {
                title: format!("Quote \"{spelling}\""),
                applicability: FixApplicability::Safe,
                edits: vec![edit],
            }
        });
        report_with_fix_when_available(
            self.report,
            &TRAILING_ZERO_FLOAT,
            span,
            DiagnosticWording::stating(statement)
                .with_help(format!("quote it to keep \"{spelling}\"")),
            fix,
        );
    }

    fn without_anchor(&self, span: Span) -> Option<Span> {
        let text = self.text(span)?;
        let Some(anchored) = text.strip_prefix('&') else {
            return Some(span);
        };
        let value_start = anchored.find(char::is_whitespace)?;
        let value = anchored.get(value_start..)?.trim_start();
        let skipped = text.len() - value.len();
        Span::new(
            ByteOffset::from_usize(span.start().to_usize() + skipped)?,
            span.end(),
        )
    }

    fn has_explicit_tag_or_quotes(&self, span: Span) -> bool {
        let source = self.document.source().text();
        let before = source.get(..span.start().to_usize()).unwrap_or_default();
        if before.ends_with(['"', '\'']) {
            return true;
        }
        let line = before.rsplit('\n').next().unwrap_or_default();
        line.trim_end()
            .rsplit([' ', '\t', ':', '-', '[', '{', ','])
            .next()
            .is_some_and(|token| token.starts_with('!'))
    }
}

/// The pattern follows `decimalWithTrailingZero`.
///
/// - [`numeric-values.go`, line 71][decimal-with-trailing-zero]
///
/// [decimal-with-trailing-zero]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/numeric-values.go#L71
fn is_plain_decimal_with_trailing_zero(text: &str) -> bool {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let Some((whole, fraction)) = unsigned.split_once('.') else {
        return false;
    };
    whole.chars().all(|character| character.is_ascii_digit())
        && fraction.chars().all(|character| character.is_ascii_digit())
        && fraction.ends_with('0')
}

/// The runner prints a YAML number with the invariant .NET `"G15"` format.
///
/// - [`NumberToken.cs`, line 30][number-token]
///
/// [number-token]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/Tokens/NumberToken.cs#L30
fn runner_number_text(text: &str) -> Option<String> {
    let number: f64 = text.parse().ok()?;
    if number == 0.0 && number.is_sign_negative() {
        return None;
    }
    let scientific = format!("{number:.precision$e}", precision = SIGNIFICANT_DIGITS - 1);
    let (_, exponent) = scientific.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let fixed_notation = number == 0.0 || (-4..15).contains(&exponent);
    let read: f64 = scientific.parse().ok()?;
    fixed_notation.then(|| format!("{read}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_with_trailing_zeros_match_the_go_pattern() {
        let cases = [
            ("1.0", true),
            ("3.10", true),
            (".0", true),
            ("+1.0", true),
            ("-0.0", true),
            ("100.0", true),
            ("1.30", true),
            ("0.", false),
            ("3.9", false),
            ("10.", false),
            ("1e10", false),
            ("0x10", false),
            ("1_0.0", false),
            ("1.0e+10", false),
            ("1.20.1", false),
            ("a.0", false),
            ("3", false),
        ];
        similar_asserts::assert_eq!(
            actual: cases
                .iter()
                .map(|(text, _)| (*text, is_plain_decimal_with_trailing_zero(text)))
                .collect::<Vec<_>>(),
            expected: cases.to_vec()
        );
    }

    #[test]
    fn runner_number_text_follows_the_g15_format() {
        similar_asserts::assert_eq!(actual: runner_number_text("3.10").as_deref(), expected: Some("3.1"));
        similar_asserts::assert_eq!(actual: runner_number_text("100.0").as_deref(), expected: Some("100"));
        similar_asserts::assert_eq!(actual: runner_number_text(".0").as_deref(), expected: Some("0"));
        similar_asserts::assert_eq!(actual: runner_number_text("+1.0").as_deref(), expected: Some("1"));
        similar_asserts::assert_eq!(actual: runner_number_text("-0.0"), expected: None);
        similar_asserts::assert_eq!(
            actual: runner_number_text("0.1000000000000000000000"),
            expected: Some("0.1".to_owned())
        );
        similar_asserts::assert_eq!(actual: runner_number_text("1234567890123456789.0"), expected: None);
        similar_asserts::assert_eq!(actual: runner_number_text("0.000010"), expected: None);
        similar_asserts::assert_eq!(actual: runner_number_text("0.00010").as_deref(), expected: Some("0.0001"));
        similar_asserts::assert_eq!(
            actual: runner_number_text("0.10000000000000001").as_deref(),
            expected: Some("0.1")
        );
        similar_asserts::assert_eq!(actual: runner_number_text("a.0"), expected: None);
    }
}
