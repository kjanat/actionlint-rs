use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::RunScript;
use actionlint_rule_analysis::subjects::RunScriptView;
use actionlint_workflow_documents::model::Templated;

pub struct EmptyRun;

pub const EMPTY_RUN_SCRIPT: RuleCode = RuleCode::new("empty-run-script", Severity::Warning);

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
            DiagnosticWording::stating("run is empty, this step does nothing"),
        );
    }
}
