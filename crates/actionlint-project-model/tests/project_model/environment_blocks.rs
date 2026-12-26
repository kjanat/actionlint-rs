use std::rc::Rc;

use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::step_sites_of;
use actionlint_workflow_documents::model::DocumentKind;

/// The names of a large workflow `env` are read once for all jobs.
#[test]
fn the_steps_of_every_job_share_one_reading_of_the_workflow_env() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "ci.yml",
            include_str!("fixtures/workflow-env-over-two-jobs-workflow.yml"),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let call_graph = ProjectCallGraph::new(&project);
    let environments: Vec<_> = step_sites_of(&project)
        .iter()
        .flat_map(|site| {
            call_graph
                .step_sequence_invocations(site.document, site.owner)
                .into_iter()
                .map(|invocation| site.inherited_environment(&invocation))
        })
        .collect();
    let first = &environments[0];
    similar_asserts::assert_eq!(
        actual: environments
            .iter()
            .map(|environment| {
                (
                    Rc::ptr_eq(&environment.blocks()[0], &first.blocks()[0]),
                    environment
                        .blocks()
                        .iter()
                        .map(|block| {
                            block
                                .first_value_named("name")
                                .and_then(|value| value.literal().cloned())
                        })
                        .collect::<Vec<_>>(),
                    environment.may_alter_git_checkout(),
                    environment.may_alter_shell_startup(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [
            (true, vec![Some("workflow".to_owned())], false, false),
            (
                true,
                vec![Some("workflow".to_owned()), Some("job".to_owned()), None],
                true,
                false,
            ),
            (
                true,
                vec![Some("workflow".to_owned()), Some("job".to_owned())],
                false,
                false,
            ),
        ]
    );
}
