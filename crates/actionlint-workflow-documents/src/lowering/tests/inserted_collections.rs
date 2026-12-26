use crate::lowering::ExpressionUsage;
use crate::lowering::InsertedCollection;
use crate::lowering::LooseMappingDefinition;
use crate::lowering::LoweringProblemKind;
use crate::model::DocumentKind;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::problem_texts;

fn inserted(
    definition: LooseMappingDefinition,
    collection: InsertedCollection,
    document: DocumentKind,
) -> LoweringProblemKind {
    LoweringProblemKind::InsertedCollectionNotExpected {
        collection,
        definition,
        document,
    }
}

#[test]
fn a_collection_under_insert_in_a_mapping_of_strings_is_a_problem_in_a_workflow() {
    let fixture = Fixture::new(indoc! {r#"
        on: push
        env:
          ${{ insert }}:
            A: b
        jobs:
          build:
            runs-on: ubuntu-latest
            env:
              ${{ insert }}: [a]
            outputs:
              ${{ insert }}:
                result: x
            container:
              image: alpine
              env:
                ${{ insert }}:
                  A: b
            strategy:
              matrix:
                include:
                  - ${{ insert }}:
                      os: linux
            steps:
              - run: echo
                env:
                  ${{ insert }}: ${{ fromJSON('{"A":"b"}') }}
              - uses: actions/checkout@v4
                with:
                  ${{ insert }}:
                    ref: main
          call:
            uses: octo/repo/.github/workflows/build.yml@main
            with:
              ${{ insert }}:
                version: 1
            secrets:
              ${{ insert }}:
                token: x
    "#});
    let workflow = DocumentKind::Workflow;
    let mapping = InsertedCollection::Mapping;
    let insert_not_allowed = LoweringProblemKind::ExpressionNotAllowed {
        usage: ExpressionUsage::InsertDirective,
    };
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &fixture.workflow()),
        expected: [
            (
                "A: b",
                inserted(LooseMappingDefinition::WorkflowEnv, mapping, workflow)
            ),
            (
                "[a]",
                inserted(
                    LooseMappingDefinition::JobEnv,
                    InsertedCollection::Sequence,
                    workflow
                )
            ),
            ("${{ insert }}", insert_not_allowed.clone()),
            (
                "A: b",
                inserted(LooseMappingDefinition::ContainerEnv, mapping, workflow)
            ),
            (
                "ref: main",
                inserted(LooseMappingDefinition::StepWith, mapping, workflow)
            ),
            ("${{ insert }}", insert_not_allowed.clone()),
            ("${{ insert }}", insert_not_allowed),
        ]
    );
}

#[test]
fn a_collection_under_insert_in_a_mapping_of_strings_is_a_problem_in_an_action_manifest() {
    let fixture = Fixture::new(indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps:
            - run: echo
              shell: bash
              env:
                ${{ insert }}:
                  A: b
            - uses: ./inner
              with:
                ${{ insert }}: ${{ fromJSON('{"a":"b"}') }}
            - uses: ./other
              with:
                ${{ insert }}:
                  a: b
    "#});
    let manifest = DocumentKind::ActionManifest;
    let mapping = InsertedCollection::Mapping;
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &fixture.manifest()),
        expected: [
            (
                "A: b",
                inserted(LooseMappingDefinition::StepEnv, mapping, manifest)
            ),
            (
                "a: b",
                inserted(LooseMappingDefinition::StepWith, mapping, manifest)
            ),
        ]
    );
    let container = Fixture::new(indoc! {r#"
        name: n
        description: d
        runs:
          using: docker
          image: Dockerfile
          env:
            ${{ insert }}:
              A: b
    "#});
    similar_asserts::assert_eq!(
        actual: problem_texts(&container, &container.manifest()),
        expected: [(
            "A: b",
            inserted(LooseMappingDefinition::ContainerRunsEnv, mapping, manifest)
        )]
    );
}
