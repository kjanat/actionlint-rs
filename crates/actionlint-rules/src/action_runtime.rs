use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ActionExecution;
use actionlint_workflow_documents::model::ActionExecution as ExecutionDeclaration;
use actionlint_workflow_documents::model::ActionRuns;
use actionlint_workflow_documents::model::NodeRuntime;

use crate::source_text_edits::verbatim_scalar_replacement;

pub struct ActionRuntime;

pub const RUNTIME_REPLACED_BY_NODE24: RuleCode =
    RuleCode::new("runtime-replaced-by-node24", Severity::Warning).reporting_deprecated_text();

impl Rule for ActionRuntime {
    type Subject = ActionExecution;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-runtime",
        "Report JavaScript action runtimes that the runner no longer runs",
        &[&RUNTIME_REPLACED_BY_NODE24],
    );

    fn check<'project>(
        &self,
        subject: &&'project ActionRuns,
        context: &RuleContext<'project, ActionExecution>,
        report: &mut Reporter,
    ) {
        let ExecutionDeclaration::JavaScript(javascript) = &subject.execution else {
            return;
        };
        let name = match javascript.runtime.value {
            NodeRuntime::Node12 => "node12",
            NodeRuntime::Node16 => "node16",
            NodeRuntime::Node20 => "node20",
            NodeRuntime::Node24 => return,
        };
        // `HandlerFactory` in the runner runs every JavaScript action with node24.
        //
        // - [`HandlerFactory.cs`, line 58][handler-factory-node24]
        //
        // [handler-factory-node24]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/HandlerFactory.cs#L58
        let wording = DiagnosticWording::stating(format!(
            "GitHub dropped \"{name}\", this action now runs on node24"
        ));
        match verbatim_scalar_replacement(context, javascript.runtime.span, name, "node24") {
            Some(edit) => report.report_with_fix(
                &RUNTIME_REPLACED_BY_NODE24,
                javascript.runtime.span,
                wording,
                ProposedFix {
                    title: format!("Replace \"{name}\" with \"node24\""),
                    applicability: FixApplicability::Safe,
                    edits: vec![edit],
                },
            ),
            None => report.report(
                &RUNTIME_REPLACED_BY_NODE24,
                javascript.runtime.span,
                wording,
            ),
        }
    }
}
