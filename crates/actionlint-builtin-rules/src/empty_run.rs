use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunScript, RunScriptView,
};
use actionlint_workflow_model::Templated;

pub struct EmptyRun;

pub const EMPTY_RUN_SCRIPT: RuleCode = RuleCode::new(
    "empty-run-script",
    Severity::Warning,
    GithubRunEffect::NoEffectOnTheRun,
);

impl Rule for EmptyRun {
    type Subject = RunScript;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "empty-run",
        "Report run steps whose script is empty",
        &[&EMPTY_RUN_SCRIPT],
    );

    fn check<'project>(
        &self,
        subject: &RunScriptView<'project>,
        _context: &RuleContext<'project, RunScript>,
        report: &mut Reporter,
    ) {
        if !subject.script.text.trim().is_empty() {
            return;
        }
        let span = subject
            .run
            .script
            .as_ref()
            .map(Templated::span)
            .filter(|span| !span.is_empty())
            .unwrap_or(subject.step.span);
        report.report(
            &EMPTY_RUN_SCRIPT,
            span,
            DiagnosticWording::stating("step runs an empty script, so it does nothing")
                .with_help("add commands or remove the step"),
        );
    }
}
