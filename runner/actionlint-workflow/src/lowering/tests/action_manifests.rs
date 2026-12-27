use std::sync::Arc;

use crate::lowering::ExpectedShape;
use crate::lowering::ExpressionUsage;
use crate::lowering::FoundShape;
use crate::lowering::GithubAcceptance;
use crate::lowering::LoweringProblemKind;
use crate::lowering::ValueDomain;
use crate::lowering::action_manifest::container_image_source;
use crate::model::ActionExecution;
use crate::model::ActionOutputValue;
use crate::model::BrandingColor;
use crate::model::BrandingColorName;
use crate::model::Condition;
use crate::model::ContainerImageSource;
use crate::model::MappingPosition;
use crate::model::NodeRuntime;
use crate::model::ResemblanceToAnAbsentDocumentedKey;
use crate::model::Templated;
use crate::model::recognised_keys;
use indoc::formatdoc;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::manifest_without_problems;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::text;

#[test]
fn a_javascript_action_lowers_metadata_inputs_outputs_and_branding() {
    let (fixture, manifest) = manifest_without_problems(indoc! {r#"
            name: Greeter
            author: Octo
            description: Says hello
            inputs:
              who:
                description: Who to greet
                required: true
                default: ${{ github.actor }}
            outputs:
              time:
                description: When
                value: ${{ steps.greet.outputs.time }}
            runs:
              using: Node24
              main: dist/index.js
              pre: dist/setup.js
              pre-if: runner.os == 'Linux'
              post: dist/cleanup.js
              post-if: always()
            branding:
              icon: activity
              color: gray-dark
        "#});
    similar_asserts::assert_eq!(actual: manifest.name.as_ref().unwrap().value, expected: "Greeter");
    similar_asserts::assert_eq!(actual: manifest.author.as_ref().unwrap().value, expected: "Octo");
    similar_asserts::assert_eq!(actual: manifest.description.as_ref().unwrap().value, expected: "Says hello");
    let input = &manifest.inputs.as_ref().unwrap().declarations[0];
    similar_asserts::assert_eq!(actual: input.id.value, expected: "who");
    assert!(input.required.as_ref().unwrap().value);
    assert!(matches!(
        input.default,
        Some(Templated::SingleExpression(_))
    ));
    let output = &manifest.outputs.as_ref().unwrap().declarations[0];
    similar_asserts::assert_eq!(actual: output.description.as_ref().unwrap().value, expected: "When");
    assert!(matches!(
        output.value,
        ActionOutputValue::Given(Templated::SingleExpression(_))
    ));
    let runs = manifest.runs.as_ref().unwrap();
    similar_asserts::assert_eq!(actual: runs.using.as_ref().unwrap().value, expected: "Node24");
    let ActionExecution::JavaScript(javascript) = &runs.execution else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: javascript.runtime.value, expected: NodeRuntime::Node24);
    similar_asserts::assert_eq!(actual: fixture.slice(javascript.runtime.span), expected: "Node24");
    similar_asserts::assert_eq!(actual: javascript.main.as_ref().unwrap().value, expected: "dist/index.js");
    similar_asserts::assert_eq!(actual: javascript.pre.as_ref().unwrap().value, expected: "dist/setup.js");
    assert!(matches!(
        javascript.pre_condition,
        Some(Condition::Implicit(_))
    ));
    similar_asserts::assert_eq!(actual: javascript.post.as_ref().unwrap().value, expected: "dist/cleanup.js");
    assert!(javascript.post_condition.is_some());
    let branding = manifest.branding.as_ref().unwrap();
    similar_asserts::assert_eq!(actual: branding.icon.as_ref().unwrap().value, expected: "activity");
    similar_asserts::assert_eq!(
        actual: branding.color.as_ref().unwrap().value,
        expected: BrandingColorName::Known(BrandingColor::GrayDark)
    );
}

#[test]
fn every_node_runtime_is_recognised() {
    for (using, runtime) in [
        ("node12", NodeRuntime::Node12),
        ("node16", NodeRuntime::Node16),
        ("node20", NodeRuntime::Node20),
        ("NODE24", NodeRuntime::Node24),
    ] {
        let (_, manifest) = manifest_without_problems(&formatdoc!(
            r#"
                runs:
                  using: {using}
                  main: index.js
            "#
        ));
        let ActionExecution::JavaScript(javascript) = &manifest.runs.unwrap().execution else {
            panic!()
        };
        similar_asserts::assert_eq!(actual: javascript.runtime.value, expected: runtime);
    }
}

#[test]
fn a_container_action_classifies_its_image() {
    let (_, manifest) = manifest_without_problems(indoc! {r#"
            runs:
              using: docker
              image: docker://alpine:3
              entrypoint: /entry.sh
              args: [--input, '${{ inputs.value }}']
              env:
                MODE: ${{ inputs.mode }}
              pre-entrypoint: /pre.sh
              pre-if: success()
              post-entrypoint: /post.sh
              post-if: failure()
        "#});
    let ActionExecution::Container(container) = &manifest.runs.as_ref().unwrap().execution else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: container.image.as_ref().unwrap().value,
        expected: ContainerImageSource::RegistryImage {
            image: "alpine:3".to_owned()
        }
    );
    similar_asserts::assert_eq!(actual: container.entrypoint.as_ref().unwrap().value, expected: "/entry.sh");
    let arguments = &container.arguments.as_ref().unwrap().value;
    similar_asserts::assert_eq!(actual: text(&arguments[0]), expected: "--input");
    assert!(matches!(arguments[1], Templated::SingleExpression(_)));
    assert!(container.environment_variables.is_some());
    similar_asserts::assert_eq!(actual: container.pre_entrypoint.as_ref().unwrap().value, expected: "/pre.sh");
    assert!(container.pre_condition.is_some());
    similar_asserts::assert_eq!(
        actual: container.post_entrypoint.as_ref().unwrap().value,
        expected: "/post.sh"
    );
    assert!(container.post_condition.is_some());
    let cases = [
        (
            "Dockerfile",
            ContainerImageSource::DockerfileInActionDirectory {
                path: "Dockerfile".to_owned(),
            },
        ),
        (
            "build/Dockerfile.release",
            ContainerImageSource::DockerfileInActionDirectory {
                path: "build/Dockerfile.release".to_owned(),
            },
        ),
        (
            "images/app.dockerfile",
            ContainerImageSource::DockerfileInActionDirectory {
                path: "images/app.dockerfile".to_owned(),
            },
        ),
        (
            "DOCKER://ghcr.io/o/i",
            ContainerImageSource::RegistryImage {
                image: "ghcr.io/o/i".to_owned(),
            },
        ),
        (
            "alpine:3",
            ContainerImageSource::Unrecognized {
                text: "alpine:3".to_owned(),
            },
        ),
    ];
    for (image, expected) in cases {
        similar_asserts::assert_eq!(actual: container_image_source(image), expected: expected, "{image}");
    }
}

/// GitHub run 49587897731 ran a step that uses an action with `branding.color: pink`.
#[test]
fn an_unknown_branding_color_lowers_without_a_problem() {
    let (_, manifest) = manifest_without_problems(indoc! {r#"
        runs:
          using: composite
          steps: []
        branding:
          color: pink
    "#});
    similar_asserts::assert_eq!(
        actual: manifest.branding.unwrap().color.unwrap().value,
        expected: BrandingColorName::Unrecognized("pink".to_owned())
    );
}

/// The runner schema `action_yaml.json` gives an action input `loose-value-type: any`, and
/// `ConvertInputs` in `ActionManifestManager.cs` reads `default` and `deprecationMessage` only.
#[test]
fn a_wrong_shape_under_an_action_input_is_marked_where_the_runner_never_reads_the_value() {
    let fixture = Fixture::new(indoc! {r#"
        inputs:
          token:
            description: [text]
            required: yes
            deprecationMessage: [gone]
        runs:
          using: node24
          main: index.js
    "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "[text]",
                LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads {
                    expected: &[ExpectedShape::String],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "yes",
                LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads {
                    expected: &[ExpectedShape::Boolean],
                    found: FoundShape::String,
                }
            ),
            (
                "[gone]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::String],
                    found: FoundShape::Sequence,
                }
            ),
        ]
    );
}

#[test]
fn plugin_runs_and_unsupported_runtimes() {
    let (_, manifest) = manifest_without_problems(indoc! {r#"
        runs:
          plugin: checkout
    "#});
    let ActionExecution::Plugin(plugin) = &manifest.runs.unwrap().execution else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: plugin.plugin.as_ref().unwrap().value, expected: "checkout");
    let fixture = Fixture::new(indoc! {r#"
            inputs:
              bad: [x]
            outputs:
              out: text
            runs:
              using: node14
              main: index.js
        "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "[x]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Mapping],
                    found: FoundShape::Sequence,
                }
            ),
            (
                "text",
                LoweringProblemKind::WrongValueShape {
                    expected: &[ExpectedShape::Mapping],
                    found: FoundShape::String,
                }
            ),
            (
                "node14",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::ActionRuntime,
                    found: "node14".to_owned(),
                    allowed: &[
                        "composite",
                        "docker",
                        "node12",
                        "node16",
                        "node20",
                        "node24"
                    ],
                }
            ),
        ]
    );
    let manifest = lowered.value.unwrap();
    similar_asserts::assert_eq!(
        actual: manifest.runs.unwrap().execution,
        expected: ActionExecution::Undetermined
    );
}

#[test]
fn runs_problems_name_the_runtime_position() {
    let fixture = Fixture::new(indoc! {r#"
            runs:
              main: index.js
            ---
        "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "main: index.js",
            LoweringProblemKind::MissingRequiredKey {
                key: "using",
                position: MappingPosition::UndeterminedActionRuns,
            }
        )]
    );
    let fixture = Fixture::new(indoc! {r#"
            runs:
              using: docker
              main: index.js
              pre-if: ${{ always() }}
        "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                indoc! {r#"
                    using: docker
                      main: index.js
                      pre-if: ${{ always() }}"#},
                LoweringProblemKind::MissingRequiredKey {
                    key: "image",
                    position: MappingPosition::ContainerActionRuns,
                }
            ),
            (
                "main",
                LoweringProblemKind::UnknownKey {
                    key: "main".to_owned(),
                    position: MappingPosition::ContainerActionRuns,
                    valid_keys: recognised_keys(MappingPosition::ContainerActionRuns),
                    valid_keys_in_the_mapping: vec!["using", "pre-if"],
                    unknown_keys_in_the_mapping: Arc::from(["main".to_owned()]),
                    acceptance: GithubAcceptance::Rejected,
                }
            ),
            (
                "${{ always() }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value
                }
            ),
        ]
    );
    let fixture = Fixture::new(indoc! {r#"
        runs:
          using: docker
          image: alpine
    "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "alpine",
            LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry
        )]
    );
    let fixture = Fixture::new("just text\n");
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(actual: lowered.value, expected: None);
}

#[test]
fn an_unknown_key_of_the_root_an_input_or_branding_is_an_extra_key_and_elsewhere_is_rejected() {
    let fixture = Fixture::new(include_str!("fixtures/extra-and-unknown-keys-action.yml"));
    let lowered = fixture.manifest();
    let acceptances: Vec<(&str, MappingPosition, GithubAcceptance)> =
        problem_texts(&fixture, &lowered)
            .into_iter()
            .filter_map(|(slice, kind)| {
                let LoweringProblemKind::UnknownKey {
                    position,
                    acceptance,
                    ..
                } = kind
                else {
                    return None;
                };
                Some((slice, position, acceptance))
            })
            .collect();
    similar_asserts::assert_eq!(
        actual: acceptances,
        expected: [
            ("links", MappingPosition::ActionManifestRoot, GithubAcceptance::AcceptedAsAnExtraKey),
            ("shade", MappingPosition::Branding, GithubAcceptance::AcceptedAsAnExtraKey),
            ("type", MappingPosition::ActionInput, GithubAcceptance::AcceptedAsAnExtraKey),
            ("type", MappingPosition::ActionOutput, GithubAcceptance::Rejected),
            ("timeout", MappingPosition::CompositeActionRuns, GithubAcceptance::Rejected),
            ("note", MappingPosition::CompositeRunScriptStep, GithubAcceptance::Rejected),
            ("note", MappingPosition::CompositeUsesActionStep, GithubAcceptance::Rejected),
        ]
    );
}

#[test]
fn an_extra_root_or_input_key_one_edit_from_an_absent_documented_key_is_recorded_without_a_problem()
{
    let fixture = Fixture::new(indoc! {r#"
        name: n
        nam: close to a present key
        autor: close to an absent key
        outputz: close to an absent key
        inputs:
          level:
            descripton: close to an absent key
            requird: close to an absent key
            required: true
        branding:
          colr: red
        runs:
          using: node20
          main: index.js
    "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered)
            .into_iter()
            .map(|(slice, _)| slice)
            .collect::<Vec<_>>(),
        expected: ["nam", "requird", "colr"]
    );
    similar_asserts::assert_eq!(
        actual: lowered
            .value
            .unwrap()
            .unrecognized
            .unknown_keys
            .into_iter()
            .map(|key| (key.key.value, key.resemblance_to_an_absent_documented_key))
            .collect::<Vec<_>>(),
        expected: [
            (
                "nam".to_owned(),
                ResemblanceToAnAbsentDocumentedKey::NoAbsentDocumentedKeyWithinOneEdit
            ),
            (
                "autor".to_owned(),
                ResemblanceToAnAbsentDocumentedKey::OneEditFromAnAbsentDocumentedKey {
                    documented_key: "author"
                }
            ),
            (
                "outputz".to_owned(),
                ResemblanceToAnAbsentDocumentedKey::OneEditFromAnAbsentDocumentedKey {
                    documented_key: "outputs"
                }
            ),
            (
                "descripton".to_owned(),
                ResemblanceToAnAbsentDocumentedKey::OneEditFromAnAbsentDocumentedKey {
                    documented_key: "description"
                }
            ),
            (
                "requird".to_owned(),
                ResemblanceToAnAbsentDocumentedKey::NoAbsentDocumentedKeyWithinOneEdit
            ),
            (
                "colr".to_owned(),
                ResemblanceToAnAbsentDocumentedKey::NoAbsentDocumentedKeyWithinOneEdit
            ),
        ]
    );
}
