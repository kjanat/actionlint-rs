use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_rule_api::{
    ActionExecution, GithubRunEffect, ProposedFix, ReportedTextTag, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{ActionExecution as ExecutionDeclaration, ActionRuns, NodeRuntime};

use crate::source_text_edits::verbatim_scalar_replacement;

pub struct ActionRuntime;

pub const RUNTIME_REPLACED_BY_NODE24: RuleCode = RuleCode {
    name: "runtime-replaced-by-node24",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::Deprecated],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ActionRuntime {
    type Subject = ActionExecution;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "action-runtime",
        description: "Report JavaScript action runtimes that the runner no longer runs",
        codes: &[&RUNTIME_REPLACED_BY_NODE24],
        code_families: &[],
    };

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
            "runs.using \"{name}\" is no longer a runner runtime, and the runner runs the action with node24"
        ))
        .with_help("set runs.using to node24");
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
