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
        Some(UsesResolution::ReusableWorkflow(_)) => Resolution::Unresolved,
        None => unavailability(project, document, uses),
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
        Some(UsesResolution::Action(_)) => Resolution::Unresolved,
        None => unavailability(project, document, uses),
    }
}

fn unavailability<'project, T>(
    project: &'project Project,
    document: &ProjectDocument,
    uses: &UsesSpecification,
) -> Resolution<'project, T> {
    let location = uses_location(document, uses);
    project
        .unavailable_references()
        .iter()
        .find(|unavailable| unavailable.location == location)
        .map_or(Resolution::Unresolved, |unavailable| {
            Resolution::Unavailable(&unavailable.reason)
        })
}

fn uses_location(document: &ProjectDocument, uses: &UsesSpecification) -> UsesLocation {
    UsesLocation {
        document: document.id(),
        span: uses.text.span,
    }
}
