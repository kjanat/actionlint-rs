use actionlint_project_model::{Action, Project, ProjectDocument, UsesLocation, UsesResolution};
use actionlint_workflow_model::UsesSpecification;

use crate::context::Resolution;

pub(crate) fn action_callee<'project>(
    project: &'project Project,
    document: &ProjectDocument,
    uses: &UsesSpecification,
) -> Resolution<'project, Action> {
    match project.uses_resolution(uses_location(document, uses)) {
        Some(UsesResolution::Action(action)) => project
            .action(action)
            .map_or(Resolution::Unresolved, Resolution::Resolved),
        Some(UsesResolution::DependsOnCallerCheckout) => Resolution::DependsOnCallerCheckout,
        Some(UsesResolution::ReusableWorkflow(_)) | None => Resolution::Unresolved,
    }
}

pub(crate) fn workflow_callee<'project>(
    project: &'project Project,
    document: &ProjectDocument,
    uses: &UsesSpecification,
) -> Resolution<'project, ProjectDocument> {
    match project.uses_resolution(uses_location(document, uses)) {
        Some(UsesResolution::ReusableWorkflow(workflow)) => project
            .document(workflow)
            .map_or(Resolution::Unresolved, Resolution::Resolved),
        Some(UsesResolution::DependsOnCallerCheckout) => Resolution::DependsOnCallerCheckout,
        Some(UsesResolution::Action(_)) | None => Resolution::Unresolved,
    }
}

fn uses_location(document: &ProjectDocument, uses: &UsesSpecification) -> UsesLocation {
    UsesLocation {
        document: document.id(),
        span: uses.text.span,
    }
}
