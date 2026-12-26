use actionlint_project_model::Action;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_workflow_documents::model::UsesSpecification;

use crate::rule_interface::Resolution;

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
