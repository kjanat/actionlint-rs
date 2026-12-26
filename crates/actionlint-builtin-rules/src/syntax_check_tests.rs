use std::sync::Arc;

use actionlint_diagnostic::{DiagnosticWording, GithubRejection};
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::document_reading::{TemplateProblem, TemplateProblemKind};
use actionlint_workflow_documents::file_dialects::{AdditionalYamlDocuments, DialectViolation};
use actionlint_workflow_documents::lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, GithubAcceptance, InsertedCollection,
    LooseMappingDefinition, LoweringProblem, LoweringProblemKind, ValueDomain,
};
use actionlint_workflow_documents::model::{
    DocumentKind, MappingPosition, PermissionScope, UnknownUsesReason,
};
use actionlint_yaml_syntax::{
    BlockScalarChompingIndicator, BlockScalarHeader, CoreSchemaScalarKind, ScalarStyle,
};

use crate::mapping_position_names::mapping_position_name;
use crate::syntax_check::{lowering_problem, template_problem};

fn span() -> Span {
    Span::empty_at(ByteOffset::ZERO)
}

fn template(kind: TemplateProblemKind) -> (&'static str, DiagnosticWording) {
    let (code, wording) = template_problem(&TemplateProblem { span: span(), kind });
    (code.name, wording)
}

fn lowering(kind: LoweringProblemKind) -> (&'static str, DiagnosticWording) {
    let reported = lowering_problem(
        &LoweringProblem { span: span(), kind },
        DocumentKind::Workflow,
    );
    (reported.code.name, reported.wording)
}

fn stated(code: &'static str, statement: &str) -> (&'static str, DiagnosticWording) {
    (code, DiagnosticWording::stating(statement))
}

fn stated_with_help(
    code: &'static str,
    statement: &str,
    help: &str,
) -> (&'static str, DiagnosticWording) {
    (code, DiagnosticWording::stating(statement).with_help(help))
}

#[test]
fn every_template_problem_has_a_message() {
    let block = BlockScalarHeader {
        chomping: BlockScalarChompingIndicator::Clip,
        explicit_indentation_indicator: None,
    };
    let cases = [
        (
            TemplateProblemKind::UnterminatedExpression {
                opening_delimiter_span: span(),
            },
            stated(
                "invalid-template",
                "expression opened with \"${{\" has no closing \"}}\"",
            ),
        ),
        (
            TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 2 },
            stated(
                "invalid-template",
                "${{ insert }} takes no parameters, and this one has 2",
            ),
        ),
        (
            TemplateProblemKind::InsertDirectiveWithSurroundingText,
            stated(
                "invalid-template",
                "${{ insert }} must be the whole mapping key",
            ),
        ),
        (
            TemplateProblemKind::InsertDirectiveOutsideMappingKey,
            stated(
                "invalid-template",
                "${{ insert }} can only be a mapping key",
            ),
        ),
        (
            TemplateProblemKind::NonScalarMappingKey,
            stated(
                "invalid-template",
                "mapping key is a collection, and GitHub Actions accepts only scalar keys",
            ),
        ),
        (
            TemplateProblemKind::RecursiveAlias {
                anchor_span: span(),
            },
            stated(
                "invalid-template",
                "alias refers to a node that contains the alias",
            ),
        ),
        (
            TemplateProblemKind::RunnerYamlEventLimitExceeded { limit: 10 },
            stated(
                "template-limit-exceeded",
                "document expands to more than 10 YAML events, the runner's limit",
            ),
        ),
        (
            TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit: 3 },
            stated(
                "template-limit-exceeded",
                "document nests deeper than 3 levels after aliases expand",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Plain,
            },
            stated(
                "invalid-scalar-tag",
                "a tag on a plain scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::SingleQuoted,
            },
            stated(
                "invalid-scalar-tag",
                "a tag on a single-quoted scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::DoubleQuoted,
            },
            stated(
                "invalid-scalar-tag",
                "a tag on a double-quoted scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Literal(block),
            },
            stated(
                "invalid-scalar-tag",
                "a tag on a literal block scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Folded(block),
            },
            stated(
                "invalid-scalar-tag",
                "a tag on a folded block scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::UnsupportedScalarTag {
                resolved_tag: Some("!custom".to_owned()),
            },
            stated(
                "invalid-scalar-tag",
                "tag !custom is not a YAML core schema scalar tag",
            ),
        ),
        (
            TemplateProblemKind::UnsupportedScalarTag { resolved_tag: None },
            stated("invalid-scalar-tag", "tag cannot be resolved"),
        ),
    ];
    for (kind, expected) in cases {
        similar_asserts::assert_eq!(actual: template(kind), expected: expected);
    }
    let tag_kinds = [
        (CoreSchemaScalarKind::Null, "null"),
        (CoreSchemaScalarKind::Boolean, "boolean"),
        (CoreSchemaScalarKind::Integer, "integer"),
        (CoreSchemaScalarKind::FloatingPoint, "floating-point"),
        (CoreSchemaScalarKind::String, "string"),
    ];
    for (tag_kind, name) in tag_kinds {
        similar_asserts::assert_eq!(
            actual: template(TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind }),
            expected: (
                "invalid-scalar-tag",
                DiagnosticWording::stating(format!("scalar does not match its {name} tag"))
            )
        );
    }
}

#[test]
fn key_and_shape_problems_have_messages() {
    let cases = [
        (
            LoweringProblemKind::UnknownKey {
                key: "nmae".to_owned(),
                position: MappingPosition::StepRunningJob,
                valid_keys: &["name"],
                valid_keys_in_the_mapping: Vec::new(),
                unknown_keys_in_the_mapping: Arc::from(["nmae".to_owned()]),
                acceptance: GithubAcceptance::Rejected,
            },
            stated_with_help(
                "unknown-key",
                "key \"nmae\" is unknown in a job",
                "valid keys are \"name\"",
            ),
        ),
        (
            LoweringProblemKind::UnknownKey {
                key: "extra".to_owned(),
                position: MappingPosition::Branding,
                valid_keys: &[],
                valid_keys_in_the_mapping: Vec::new(),
                unknown_keys_in_the_mapping: Arc::from(["extra".to_owned()]),
                acceptance: GithubAcceptance::Ignored,
            },
            stated(
                "unknown-key",
                "key \"extra\" is unknown in branding, and GitHub Actions ignores it",
            ),
        ),
        (
            LoweringProblemKind::MissingRequiredKey {
                key: "runs",
                position: MappingPosition::ActionManifestRoot,
            },
            stated(
                "missing-required-key",
                "the action manifest needs key \"runs\"",
            ),
        ),
        (
            LoweringProblemKind::MissingOneOfKeys {
                keys: &["run", "uses"],
                position: MappingPosition::UndeterminedCompositeStep,
            },
            stated(
                "missing-one-of-keys",
                "a step of a composite action needs one of the keys \"run\", \"uses\"",
            ),
        ),
        (
            LoweringProblemKind::AmbiguousStepKind {
                keys: vec!["run", "uses"],
                position: MappingPosition::UndeterminedStep,
            },
            stated(
                "ambiguous-step-kind",
                "step has the keys \"run\", \"uses\", and a step takes exactly one of them",
            ),
        ),
        (
            LoweringProblemKind::EmptyString,
            stated(
                "empty-string",
                "value is an empty string, and this key needs text",
            ),
        ),
        (
            LoweringProblemKind::DuplicateKey {
                key: "name".to_owned(),
                first_occurrence: span(),
            },
            stated(
                "duplicate-key",
                "key \"name\" appears earlier in this mapping",
            ),
        ),
        (
            LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
            stated(
                "container-image-without-docker-prefix",
                "runs.image names a registry image without the docker:// prefix, and the runner fails the job that calls this action by owner/repository@ref when the job sets up",
            ),
        ),
        (
            LoweringProblemKind::UnknownEvent {
                name: "pullreq".to_owned(),
            },
            stated(
                "unknown-event",
                "event \"pullreq\" is unknown, and GitHub Actions rejects a workflow with an unknown event",
            ),
        ),
        (
            LoweringProblemKind::AdditionalYamlDocument {
                handling: AdditionalYamlDocuments::IgnoredAfterTheFirst,
            },
            stated_with_help(
                "additional-yaml-document",
                "another YAML document starts here, and GitHub Actions reads the first document of a workflow file and ignores the later ones",
                "remove this document or move it to its own file",
            ),
        ),
        (
            LoweringProblemKind::AdditionalYamlDocument {
                handling: AdditionalYamlDocuments::RejectTheFile,
            },
            stated_with_help(
                "additional-yaml-document",
                "another YAML document starts here, and the runner fails the step that uses this action",
                "remove this document or move it to its own file",
            ),
        ),
    ];
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(kind, _)| (kind.clone(), lowering(kind.clone())))
            .collect::<Vec<_>>(),
        expected: cases.to_vec()
    );
    const EXPECTED_SHAPES: &[ExpectedShape] = &[
        ExpectedShape::Mapping,
        ExpectedShape::Sequence,
        ExpectedShape::String,
        ExpectedShape::Boolean,
        ExpectedShape::Number,
        ExpectedShape::Null,
    ];
    let found_shapes = [
        (FoundShape::Null, "null"),
        (FoundShape::Boolean, "a boolean"),
        (FoundShape::Number, "a number"),
        (FoundShape::String, "a string"),
        (FoundShape::Sequence, "a sequence"),
        (FoundShape::Mapping, "a mapping"),
    ];
    similar_asserts::assert_eq!(
        actual: found_shapes
            .iter()
            .map(|(found, _)| {
                (
                    *found,
                    lowering(LoweringProblemKind::WrongValueShape {
                        expected: EXPECTED_SHAPES,
                        found: *found,
                    }),
                )
            })
            .collect::<Vec<_>>(),
        expected: found_shapes
            .iter()
            .map(|(found, name)| {
                (
                    *found,
                    stated(
                        "wrong-value-shape",
                        &format!(
                            "value is {name}, and a mapping or a sequence or a string or a boolean or a number or null is expected here"
                        ),
                    ),
                )
            })
            .collect::<Vec<_>>()
    );
    let usages = [
        (
            ExpressionUsage::Value,
            "this value cannot contain an expression",
        ),
        (
            ExpressionUsage::MappingKey,
            "this mapping key cannot be an expression",
        ),
        (
            ExpressionUsage::InsertDirective,
            "${{ insert }} is not allowed here",
        ),
    ];
    similar_asserts::assert_eq!(
        actual: usages
            .iter()
            .map(|(usage, _)| {
                (
                    *usage,
                    lowering(LoweringProblemKind::ExpressionNotAllowed { usage: *usage }),
                )
            })
            .collect::<Vec<_>>(),
        expected: usages
            .iter()
            .map(|(usage, message)| (*usage, stated("expression-not-allowed", message)))
            .collect::<Vec<_>>()
    );
    let violations = [
        (
            DialectViolation::AnchorNotSupported,
            DocumentKind::ActionManifest,
            "file-dialect-violation",
            "the runner rejects YAML anchors in an action manifest and fails the step that uses the action",
        ),
        (
            DialectViolation::AliasNotSupported,
            DocumentKind::ActionManifest,
            "file-dialect-violation",
            "the runner rejects YAML aliases in an action manifest and fails the step that uses the action",
        ),
        (
            DialectViolation::MergeKeyNotSupported,
            DocumentKind::ActionManifest,
            "file-dialect-violation",
            "the runner rejects YAML merge keys in an action manifest and fails the step that uses the action",
        ),
        (
            DialectViolation::MergeKeyNotSupported,
            DocumentKind::Workflow,
            "file-dialect-violation",
            "GitHub Actions rejects YAML merge keys in a workflow file",
        ),
    ];
    similar_asserts::assert_eq!(
        actual: violations
            .iter()
            .map(|(violation, document, _, _)| {
                (
                    *violation,
                    *document,
                    lowering(LoweringProblemKind::DialectViolation {
                        violation: *violation,
                        document: *document,
                    }),
                )
            })
            .collect::<Vec<_>>(),
        expected: violations
            .iter()
            .map(|(violation, document, code, message)| {
                (*violation, *document, stated(code, message))
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn value_domain_problems_name_the_domain() {
    let domains = [
        (ValueDomain::PermissionsShorthand, "permissions value"),
        (
            ValueDomain::PermissionLevel {
                scope: PermissionScope::Contents,
            },
            "permission level",
        ),
        (
            ValueDomain::WorkflowCallInputType,
            "workflow_call input type",
        ),
        (
            ValueDomain::WorkflowDispatchInputType,
            "workflow_dispatch input type",
        ),
        (ValueDomain::ConcurrencyQueue, "concurrency queue"),
        (ValueDomain::CacheMode, "cache-mode value"),
        (ValueDomain::ActionRuntime, "runs.using value"),
        (ValueDomain::CalledWorkflowSecrets, "secrets value"),
    ];
    for (domain, name) in domains {
        similar_asserts::assert_eq!(
            actual: lowering(LoweringProblemKind::DisallowedValue {
                domain,
                found: "x".to_owned(),
                allowed: &["a", "b"],
            }),
            expected: stated(
                "disallowed-value",
                &format!("{name} \"x\" is not one of \"a\", \"b\"")
            )
        );
    }
}

#[test]
fn a_disallowed_value_in_an_action_manifest_takes_the_code_github_rejects_at_load() {
    let reported = lowering_problem(
        &LoweringProblem {
            span: span(),
            kind: LoweringProblemKind::DisallowedValue {
                domain: ValueDomain::ActionRuntime,
                found: "python3".to_owned(),
                allowed: &["composite", "docker"],
            },
        },
        DocumentKind::ActionManifest,
    );
    similar_asserts::assert_eq!(
        actual: (
            reported.code.name,
            reported.code.github_rejection,
            reported.reading,
            reported.wording,
        ),
        expected: (
            "disallowed-value",
            Some(GithubRejection::WhenGithubLoadsTheFile),
            None,
            DiagnosticWording::stating(
                "runs.using value \"python3\" is not one of \"composite\", \"docker\""
            )
        )
    );
}

/// GitHub run 49587897296 failed the step that uses an action with an empty composite step
/// `uses`, and run 49587897226 the step that uses an action with a null input definition.
#[test]
fn an_empty_uses_and_a_wrong_value_shape_take_one_code_in_a_workflow_and_an_action_manifest() {
    let code_and_effect = |kind: LoweringProblemKind, document: DocumentKind| {
        let reported = lowering_problem(&LoweringProblem { span: span(), kind }, document);
        (
            reported.code.name,
            reported.code.github_rejection,
            reported.reading,
        )
    };
    let rejected_at_load = |name| (name, Some(GithubRejection::WhenGithubLoadsTheFile), None);
    let empty_uses = || LoweringProblemKind::InvalidUsesReference {
        reason: UnknownUsesReason::Empty,
    };
    let null_input = || LoweringProblemKind::WrongValueShape {
        expected: &[ExpectedShape::Mapping],
        found: FoundShape::Null,
    };
    similar_asserts::assert_eq!(
        actual: [
            code_and_effect(empty_uses(), DocumentKind::ActionManifest),
            code_and_effect(null_input(), DocumentKind::ActionManifest),
            code_and_effect(empty_uses(), DocumentKind::Workflow),
            code_and_effect(null_input(), DocumentKind::Workflow),
        ],
        expected: [
            rejected_at_load("invalid-uses-reference"),
            rejected_at_load("wrong-value-shape"),
            rejected_at_load("invalid-uses-reference"),
            rejected_at_load("wrong-value-shape"),
        ]
    );
}

#[test]
fn uses_reference_problems_have_messages() {
    let reasons = [
        (UnknownUsesReason::Empty, "uses value is empty"),
        (
            UnknownUsesReason::ContainsExpression,
            "uses value cannot contain an expression",
        ),
        (
            UnknownUsesReason::SelfRepositoryPathWithRef,
            "a path in this repository is read at the same revision and takes no @ref",
        ),
        (
            UnknownUsesReason::MissingRef,
            "repository reference has no @ref",
        ),
        (
            UnknownUsesReason::RepeatedAtSign,
            "repository reference has more than one @",
        ),
        (
            UnknownUsesReason::MissingOwner,
            "repository reference has no owner/ before the repository name",
        ),
        (
            UnknownUsesReason::EmptyOwnerRepositoryOrRef,
            "repository reference has an empty owner, repository or ref",
        ),
        (
            UnknownUsesReason::UnusableHostUrl,
            "host URL of the reference is unusable",
        ),
        (
            UnknownUsesReason::PathDoesNotIdentifyRepository,
            "reference path does not identify an owner and a repository",
        ),
    ];
    for (reason, message) in reasons {
        similar_asserts::assert_eq!(
            actual: lowering(LoweringProblemKind::InvalidUsesReference { reason }),
            expected: stated("invalid-uses-reference", message)
        );
    }
}

#[test]
fn every_mapping_position_has_a_distinct_name() {
    let positions = [
        MappingPosition::WorkflowRoot,
        MappingPosition::Triggers,
        MappingPosition::EventConfiguration,
        MappingPosition::ScheduleEntry,
        MappingPosition::WorkflowCallTrigger,
        MappingPosition::WorkflowCallInput,
        MappingPosition::WorkflowCallSecret,
        MappingPosition::WorkflowCallOutput,
        MappingPosition::WorkflowDispatchTrigger,
        MappingPosition::WorkflowDispatchInput,
        MappingPosition::RepositoryDispatchTrigger,
        MappingPosition::Permissions,
        MappingPosition::Defaults,
        MappingPosition::RunDefaults,
        MappingPosition::Concurrency,
        MappingPosition::StepRunningJob,
        MappingPosition::ReusableWorkflowCallJob,
        MappingPosition::Strategy,
        MappingPosition::Matrix,
        MappingPosition::RunsOn,
        MappingPosition::DeploymentEnvironment,
        MappingPosition::JobContainer,
        MappingPosition::ServiceContainer,
        MappingPosition::ContainerCredentials,
        MappingPosition::Snapshot,
        MappingPosition::RunScriptStep,
        MappingPosition::UsesActionStep,
        MappingPosition::WaitStep,
        MappingPosition::WaitAllStep,
        MappingPosition::CancelStep,
        MappingPosition::ParallelSteps,
        MappingPosition::UndeterminedStep,
        MappingPosition::ActionManifestRoot,
        MappingPosition::ActionInput,
        MappingPosition::ActionOutput,
        MappingPosition::ContainerActionRuns,
        MappingPosition::JavaScriptActionRuns,
        MappingPosition::CompositeActionRuns,
        MappingPosition::PluginActionRuns,
        MappingPosition::UndeterminedActionRuns,
        MappingPosition::Branding,
        MappingPosition::CompositeRunScriptStep,
        MappingPosition::CompositeUsesActionStep,
        MappingPosition::UndeterminedCompositeStep,
    ];
    let empty_or_shared_names: Vec<(MappingPosition, &str)> = positions
        .into_iter()
        .map(|position| (position, mapping_position_name(position)))
        .filter(|(position, name)| {
            name.is_empty()
                || positions
                    .into_iter()
                    .any(|other| other != *position && mapping_position_name(other) == *name)
        })
        .collect();
    similar_asserts::assert_eq!(actual: empty_or_shared_names, expected: []);
}

#[test]
fn a_collection_under_insert_names_the_mapping_and_what_github_does_in_each_document_kind() {
    similar_asserts::assert_eq!(
        actual: lowering(LoweringProblemKind::InsertedCollectionNotExpected {
            collection: InsertedCollection::Mapping,
            definition: LooseMappingDefinition::StepEnv,
            document: DocumentKind::Workflow,
        }),
        expected: stated_with_help(
            "inserted-collection-not-expected",
            "the value of ${{ insert }} is a mapping in \"step-env\", and GitHub Actions rejects the file",
            "write the entries under \"step-env\" without ${{ insert }}, or insert them from an expression such as ${{ fromJSON('{\"A\":\"b\"}') }}",
        )
    );
    similar_asserts::assert_eq!(
        actual: lowering(LoweringProblemKind::InsertedCollectionNotExpected {
            collection: InsertedCollection::Sequence,
            definition: LooseMappingDefinition::StepWith,
            document: DocumentKind::ActionManifest,
        }),
        expected: stated_with_help(
            "inserted-collection-not-expected",
            "the value of ${{ insert }} is a sequence in \"step-with\", and the runner fails the step",
            "write the entries under \"step-with\" without ${{ insert }}, or insert them from an expression such as ${{ fromJSON('{\"A\":\"b\"}') }}",
        )
    );
}

/// The runner schema `action_yaml.json` gives an action input `loose-value-type: any`, and
/// `ConvertInputs` in `ActionManifestManager.cs` reads `default` and `deprecationMessage` only.
#[test]
fn a_wrong_shape_of_a_value_the_runner_never_reads_takes_the_ignored_reading() {
    let reported = lowering_problem(
        &LoweringProblem {
            span: span(),
            kind: LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads {
                expected: &[ExpectedShape::Boolean],
                found: FoundShape::String,
            },
        },
        DocumentKind::ActionManifest,
    );
    similar_asserts::assert_eq!(
        actual: (reported.code.name, reported.reading, reported.wording),
        expected: (
            "wrong-value-shape",
            Some(GithubReading::AcceptedAndIgnored),
            DiagnosticWording::stating(
                "value is a string, a boolean is expected here, and the runner never reads this value"
            )
        )
    );
}

#[test]
fn an_unknown_key_that_github_ignores_and_a_later_workflow_document_take_the_ignored_reading() {
    let reading_of = |kind: LoweringProblemKind, document: DocumentKind| {
        let reported = lowering_problem(&LoweringProblem { span: span(), kind }, document);
        (reported.code.name, reported.reading)
    };
    let unknown_key = |acceptance| LoweringProblemKind::UnknownKey {
        key: "branch".to_owned(),
        position: MappingPosition::WorkflowRoot,
        acceptance,
        valid_keys: &[],
        valid_keys_in_the_mapping: Vec::new(),
        unknown_keys_in_the_mapping: Arc::from([]),
    };
    similar_asserts::assert_eq!(
        actual: [
            reading_of(unknown_key(GithubAcceptance::Rejected), DocumentKind::Workflow),
            reading_of(unknown_key(GithubAcceptance::Rejected), DocumentKind::ActionManifest),
            reading_of(unknown_key(GithubAcceptance::Ignored), DocumentKind::Workflow),
            reading_of(
                LoweringProblemKind::AdditionalYamlDocument {
                    handling: AdditionalYamlDocuments::IgnoredAfterTheFirst,
                },
                DocumentKind::Workflow,
            ),
            reading_of(
                LoweringProblemKind::AdditionalYamlDocument {
                    handling: AdditionalYamlDocuments::RejectTheFile,
                },
                DocumentKind::ActionManifest,
            ),
            reading_of(
                LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
                DocumentKind::ActionManifest,
            ),
        ],
        expected: [
            ("unknown-key", None),
            ("unknown-key", None),
            ("unknown-key", Some(GithubReading::AcceptedAndIgnored)),
            ("additional-yaml-document", Some(GithubReading::AcceptedAndIgnored)),
            ("additional-yaml-document", None),
            (
                "container-image-without-docker-prefix",
                Some(GithubReading::Rejected(
                    GithubRejection::WhereGithubEvaluatesThePlace
                )),
            ),
        ]
    );
}
