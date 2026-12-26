use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleFindingDecision;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecyclePolicySets;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleProof;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleRuleLevel;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_project_model::runner_inventory_and_support_lifecycle::assess_lifecycle_finding;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::StepWith;
use actionlint_rule_analysis::subjects::StepWithView;
use actionlint_workflow_documents::model::ActionHost;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::UsesReference;

use crate::lifecycle_report::lifecycle_report_of;
use crate::lifecycle_report::severity_of;
use crate::node_release_schedule::NODE_RELEASE_SCHEDULE_URL;
use crate::node_release_schedule::NodeReleasePhase;
use crate::node_release_schedule::node_lifecycle;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuntimeLifecycle {
    pub repository_service: WorkflowService,
    pub lifecycle_policies: Vec<LifecyclePolicy>,
    pub enforced_lifecycle_policies: Vec<LifecyclePolicy>,
    pub level: LifecycleRuleLevel,
}

pub const RUNTIME_SUPPORT_ENDS: RuleCode = RuleCode::new("support-ends", Severity::Warning);

pub const RUNTIME_SUPPORT_STARTS: RuleCode = RuleCode::new("support-starts", Severity::Warning);

fn is_setup_node(reference: &UsesReference) -> bool {
    match reference {
        UsesReference::Repository(repository) => {
            repository.host == ActionHost::DefaultHost
                && repository.owner.eq_ignore_ascii_case("actions")
                && repository.repository.eq_ignore_ascii_case("setup-node")
                && repository.subpath.is_none()
        }
        UsesReference::UnresolvableRepository(_)
        | UsesReference::Workspace { .. }
        | UsesReference::SelfRepository { .. }
        | UsesReference::ContainerImage { .. }
        | UsesReference::Unknown(_) => false,
    }
}

impl Rule for RuntimeLifecycle {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "runtime-lifecycle",
        "Report Node.js releases that actions/setup-node selects outside their supported lifetime",
        &[&RUNTIME_SUPPORT_ENDS, &RUNTIME_SUPPORT_STARTS],
    );

    /// Ported from `RuntimeLifecycleChecks` and `NodeLifecycle` of the Go implementation.
    ///
    /// - [`runtime-lifecycle.go`, lines 31 to 66][go-rule]
    /// - [`node.go`, lines 45 to 68][node-lifecycle]
    ///
    /// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/correctness/runtime-lifecycle.go#L31-L66
    /// [node-lifecycle]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/node.go#L45-L68
    fn check<'project>(
        &self,
        subject: &StepWithView<'project>,
        context: &RuleContext<'project, StepWith>,
        report: &mut Reporter,
    ) {
        let Some(as_of) = context.project().assessment_date() else {
            return;
        };
        if !is_setup_node(&subject.uses.reference) {
            return;
        }
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let Some(Templated::Literal(version)) =
            inputs.value.entries.iter().find_map(|entry| match entry {
                TemplatedMappingEntry::Named { name, value }
                    if equals_ordinal_ignore_case(&name.value, "node-version") =>
                {
                    Some(value)
                }
                TemplatedMappingEntry::Named { .. }
                | TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
        else {
            return;
        };
        let Some(lifecycle) = version
            .value
            .text_that_the_action_receives()
            .and_then(|text| node_lifecycle(text.trim(), as_of, self.repository_service.kind()))
        else {
            return;
        };
        let decision = assess_lifecycle_finding(
            &LifecycleProof::of(lifecycle.event.clone()),
            LifecyclePolicySets {
                project: &self.lifecycle_policies,
                enforced: &self.enforced_lifecycle_policies,
            },
            self.level,
        );
        let policies = match decision {
            LifecycleFindingDecision::Hidden => return,
            LifecycleFindingDecision::ReportedAtTheSeverityOfItsCode => None,
            LifecycleFindingDecision::Reported {
                severity, policies, ..
            } => Some((severity_of(severity), policies)),
        };
        let major = lifecycle.release.major;
        let (code, statement, help) = match lifecycle.phase {
            NodeReleasePhase::NotYetReleased => (
                &RUNTIME_SUPPORT_STARTS,
                format!(
                    "Node.js {major} is scheduled for release on {} and is not yet available",
                    lifecycle.release.start
                ),
                "select a released Node.js version",
            ),
            NodeReleasePhase::Supported => (
                &RUNTIME_SUPPORT_ENDS,
                format!(
                    "support for Node.js {major} ends on {}",
                    lifecycle.release.end
                ),
                "plan a move to a newer Node.js release",
            ),
            NodeReleasePhase::SupportEnded => (
                &RUNTIME_SUPPORT_ENDS,
                format!(
                    "support for Node.js {major} ended on {}",
                    lifecycle.release.end
                ),
                "select a supported Node.js release",
            ),
        };
        let wording = DiagnosticWording::stating(statement)
            .with_help(format!("{help}, see {NODE_RELEASE_SCHEDULE_URL}"));
        match policies {
            Some((severity, policies)) => report.report_with_lifecycle(
                code,
                version.span,
                lifecycle_report_of(&lifecycle.event, &policies),
                severity,
                wording,
            ),
            None => report.report(code, version.span, wording),
        }
    }
}
