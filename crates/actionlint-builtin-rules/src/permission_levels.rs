use actionlint_workflow_documents::model::PERMISSION_SCOPES;
use actionlint_workflow_documents::model::PermissionGrant;
use actionlint_workflow_documents::model::PermissionLevel;
use actionlint_workflow_documents::model::PermissionScope;
use actionlint_workflow_documents::model::Permissions;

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

/// The shorthand grants follow the `Permissions` constructor, which caps `models` and
/// `vulnerability-alerts` at read.
///
/// - the constructor: [`Permissions.cs`, line 38][constructor]
/// - the `models` cap: [`Permissions.cs`, lines 60 to 62][models-cap]
/// - the `vulnerability-alerts` cap: [`Permissions.cs`, lines 73 to 75][vulnerability-alerts-cap]
///
/// [constructor]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Permissions.cs#L38
/// [models-cap]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Permissions.cs#L60-L62
/// [vulnerability-alerts-cap]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Permissions.cs#L73-L75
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
