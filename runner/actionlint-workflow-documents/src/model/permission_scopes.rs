use crate::model::execution_settings::PermissionScope;

pub const PERMISSION_SCOPES: [(PermissionScope, &str); 20] = [
    (PermissionScope::Actions, "actions"),
    (PermissionScope::ArtifactMetadata, "artifact-metadata"),
    (PermissionScope::Attestations, "attestations"),
    (PermissionScope::Checks, "checks"),
    (PermissionScope::CodeQuality, "code-quality"),
    (PermissionScope::Contents, "contents"),
    (PermissionScope::CopilotRequests, "copilot-requests"),
    (PermissionScope::Deployments, "deployments"),
    (PermissionScope::Discussions, "discussions"),
    (PermissionScope::Drives, "drives"),
    (PermissionScope::IdToken, "id-token"),
    (PermissionScope::Issues, "issues"),
    (PermissionScope::Models, "models"),
    (PermissionScope::Packages, "packages"),
    (PermissionScope::Pages, "pages"),
    (PermissionScope::PullRequests, "pull-requests"),
    (PermissionScope::RepositoryProjects, "repository-projects"),
    (PermissionScope::SecurityEvents, "security-events"),
    (PermissionScope::Statuses, "statuses"),
    (PermissionScope::VulnerabilityAlerts, "vulnerability-alerts"),
];

pub fn permission_scope_name(scope: PermissionScope) -> &'static str {
    PERMISSION_SCOPES
        .iter()
        .find(|(known, _)| *known == scope)
        .map_or("", |(_, name)| name)
}

pub fn permission_levels_of(scope: PermissionScope) -> &'static [&'static str] {
    match scope {
        PermissionScope::CopilotRequests | PermissionScope::IdToken => &["write", "none"],
        PermissionScope::Models | PermissionScope::VulnerabilityAlerts => &["read", "none"],
        PermissionScope::Actions
        | PermissionScope::ArtifactMetadata
        | PermissionScope::Attestations
        | PermissionScope::Checks
        | PermissionScope::CodeQuality
        | PermissionScope::Contents
        | PermissionScope::Deployments
        | PermissionScope::Discussions
        | PermissionScope::Drives
        | PermissionScope::Issues
        | PermissionScope::Packages
        | PermissionScope::Pages
        | PermissionScope::PullRequests
        | PermissionScope::RepositoryProjects
        | PermissionScope::SecurityEvents
        | PermissionScope::Statuses => &["read", "write", "none"],
    }
}
