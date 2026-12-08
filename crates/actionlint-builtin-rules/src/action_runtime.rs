use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    ActionExecution, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{ActionExecution as ExecutionDeclaration, ActionRuns, NodeRuntime};

pub struct ActionRuntime;

pub const RUNTIME_REPLACED_BY_NODE24: RuleCode = RuleCode {
    name: "runtime-replaced-by-node24",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ActionRuntime {
    type Subject = ActionExecution;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "action-runtime",
        description: "Report JavaScript action runtimes that the runner no longer runs",
        codes: &[&RUNTIME_REPLACED_BY_NODE24],
    };

    fn check<'project>(
        &self,
        subject: &&'project ActionRuns,
        _context: &RuleContext<'project, ActionExecution>,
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
        // HandlerFactory runs every JavaScript action with node24 at upstream/actions-runner src/Runner.Worker/Handlers/HandlerFactory.cs:58.
        report.report(
            &RUNTIME_REPLACED_BY_NODE24,
            javascript.runtime.span,
            format!("runs.using \"{name}\" is no longer a runner runtime, and the runner runs the action with node24; set runs.using to node24"),
        );
    }
}
