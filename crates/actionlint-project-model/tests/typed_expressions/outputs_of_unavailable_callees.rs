use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::typed_expressions::TypedProjectExpressions;
use actionlint_project_model::typed_expressions::unavailable_references_behind_output_reads;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

const READS_OF_OUTPUTS: &str = indoc! {r#"
    on: push
    jobs:
      call:
        uses: owner/repository/.github/workflows/build.yml@v1
      build:
        needs: [call]
        runs-on: ubuntu-latest
        steps:
          - id: checkout
            uses: actions/checkout@v4
          - id: script
            run: echo
          - run: echo ${{ steps.CHECKOUT.outputs.ref }}
          - run: echo ${{ needs['call'].outputs.version }}
          - run: echo ${{ steps.script.outputs.value }} ${{ github.sha }}
          - run: echo ${{ steps[github.job].outputs.value }} ${{ needs.build.result }}
"#};

#[test]
fn a_read_of_outputs_names_the_unavailable_callee_behind_them() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            READS_OF_OUTPUTS,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let sites: Vec<_> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (location, reference) in sites {
        builder
            .record_unavailable_reference(UnavailableReference {
                site: location,
                reference,
                reason: ReferenceUnavailability::NotCachedWhileOffline,
            })
            .unwrap();
    }
    let project = builder.build();
    let expressions = TypedProjectExpressions::new(&project);
    let reads: Vec<(&str, Vec<&str>)> = expressions
        .expression_occurrences()
        .iter()
        .map(|occurrence| {
            (
                occurrence.expression.text.as_str(),
                unavailable_references_behind_output_reads(&project, occurrence)
                    .into_iter()
                    .map(|unavailable| unavailable.reference.as_str())
                    .collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: reads,
        expected: [
            (" steps.CHECKOUT.outputs.ref ", vec!["actions/checkout@v4"]),
            (
                " needs['call'].outputs.version ",
                vec!["owner/repository/.github/workflows/build.yml@v1"]
            ),
            (" steps.script.outputs.value ", vec![]),
            (" github.sha ", vec![]),
            (" steps[github.job].outputs.value ", vec![]),
            (" needs.build.result ", vec![]),
        ]
    );
}
