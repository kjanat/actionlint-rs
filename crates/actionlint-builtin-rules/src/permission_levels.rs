use actionlint_workflow_lowering::PERMISSION_SCOPES;
use actionlint_workflow_model::{PermissionGrant, PermissionLevel, PermissionScope, Permissions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AccessRank {
    NoAccess,
    Read,
    Write,
}

impl AccessRank {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::NoAccess => "none",
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

// The shorthand grants follow the Permissions constructor in upstream/actions-runner src/Sdk/WorkflowParser/Permissions.cs:38, which caps models and vulnerability-alerts at read.
pub(crate) fn access_of(permissions: &Permissions, scope: PermissionScope) -> AccessRank {
    let read_only_scope = matches!(
        scope,
        PermissionScope::Models | PermissionScope::VulnerabilityAlerts
    );
    match &permissions.grant {
        PermissionGrant::ReadAll => AccessRank::Read,
        PermissionGrant::WriteAll if read_only_scope => AccessRank::Read,
        PermissionGrant::WriteAll => AccessRank::Write,
        PermissionGrant::PerScope(scopes) => scopes
            .iter()
            .find(|granted| granted.scope.value == scope)
            .map_or(AccessRank::NoAccess, |granted| match granted.level.value {
                PermissionLevel::NoAccess => AccessRank::NoAccess,
                PermissionLevel::Read => AccessRank::Read,
                PermissionLevel::Write => AccessRank::Write,
            }),
    }
}

pub(crate) fn all_permission_scopes() -> impl Iterator<Item = (PermissionScope, &'static str)> {
    PERMISSION_SCOPES.into_iter()
}
