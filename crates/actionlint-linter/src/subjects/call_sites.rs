use actionlint_semantic::Action;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSiteId;
use actionlint_workflow_documents::model::UsesSpecification;

use crate::interface::Resolution;

pub(crate) fn action_callee<'project>(
    project: &'project Project,
    document: &ProjectDocument,
    uses: &UsesSpecification,
) -> Resolution<'project, Action> {
    let site = UsesSiteId::step(document.id(), uses);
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
