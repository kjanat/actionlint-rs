use crate::Severity;

/// The lifecycle event of a finding and the policies whose notifications have started, as the
/// `lifecycle` object of a Go report carries them.
///
/// - [`diagnostic.go`, lines 40 to 58][go-report]
///
/// [go-report]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/diagnostic.go#L40-L58
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LifecycleReport {
    pub subject: String,
    pub name: String,
    pub event: String,
    pub source: String,
    pub announced_on: Option<String>,
    pub effective_on: Option<String>,
    pub as_of: String,
    pub policies: Vec<LifecyclePolicyReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LifecyclePolicyReport {
    pub id: String,
    pub description: String,
    pub origin: String,
    pub severity: Severity,
    pub starts_on: String,
    pub enforcement: LifecyclePolicyEnforcement,
}

/// A project policy is optional: the project can lower or suppress the finding. An enforced
/// policy is required.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LifecyclePolicyEnforcement {
    Optional,
    Required,
}
