use actionlint_project_model::{
    Action, Project, ProjectDocument, UsesLocation, UsesResolution, UsesSiteId,
};
use actionlint_workflow_model::UsesSpecification;

use crate::context::Resolution;

pub(crate) fn action_callee<'project>(
    project: &'project Project,
    document: &ProjectDocument,
    uses: &UsesSpecification,
) -> Resolution<'project, Action> {
    let site = UsesSiteId::step(uses_location(document, uses));
    match project.uses_resolution(site) {
        Some(UsesResolution::Action(action)) => project
            .action(action)
            .map_or(Resolution::Unresolved, Resolution::Resolved),
        Some(UsesResolution::DependsOnCallerCheckout) => Resolution::DependsOnCallerCheckout,
        Some(UsesResolution::ReusableWorkflow(_) | UsesResolution::LocalWorkflowFileMissing) => {
            Resolution::Unresolved
        }
        None => project
            .unavailable_reference(site)
            .map_or(Resolution::Unresolved, Resolution::Unavailable),
    }
}

pub(crate) fn uses_location(document: &ProjectDocument, uses: &UsesSpecification) -> UsesLocation {
    UsesLocation {
        document: document.id(),
        span: uses.text.span,
    }
}
