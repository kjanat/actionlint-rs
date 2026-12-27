use actionlint_diagnostics::LifecyclePolicyEnforcement;
use actionlint_diagnostics::LifecyclePolicyReport;
use actionlint_diagnostics::LifecycleReport;
use actionlint_diagnostics::Severity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEnforcement;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEvent;
use actionlint_project_model::runner_inventory_and_support_lifecycle::NotificationSeverity;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ReportedLifecyclePolicy;

pub(crate) fn severity_of(severity: NotificationSeverity) -> Severity {
    match severity {
        NotificationSeverity::Information => Severity::Information,
        NotificationSeverity::Warning => Severity::Warning,
        NotificationSeverity::Error => Severity::Error,
    }
}

/// The report of a finding that a started notification decides, as `lifecycleReport` of the Go
/// implementation builds it.
///
/// - [`lifecycle.go`, lines 75 to 91][lifecycle-report]
///
/// [lifecycle-report]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/policy/lifecycle.go#L75-L91
pub(crate) fn lifecycle_report_of(
    event: &LifecycleEvent,
    policies: &[ReportedLifecyclePolicy],
) -> LifecycleReport {
    LifecycleReport {
        subject: event.subject.name().to_owned(),
        name: event.name.clone(),
        event: event.kind.name().to_owned(),
        source: event.source.clone(),
        announced_on: event.announced.map(|date| date.to_string()),
        effective_on: event.effective.map(|date| date.to_string()),
        as_of: event.as_of.to_string(),
        policies: policies
            .iter()
            .map(|reported| LifecyclePolicyReport {
                id: reported.decision.policy_id.clone(),
                description: reported.decision.description.clone(),
                origin: reported.decision.origin.clone(),
                severity: severity_of(reported.decision.severity),
                starts_on: reported.decision.starts_on.to_string(),
                enforcement: match reported.enforcement {
                    LifecycleEnforcement::ProjectPolicy => LifecyclePolicyEnforcement::Optional,
                    LifecycleEnforcement::EnforcedPolicy => LifecyclePolicyEnforcement::Required,
                },
            })
            .collect(),
    }
}
