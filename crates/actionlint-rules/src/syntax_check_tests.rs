use std::sync::Arc;

use actionlint_analysis::rule_interface::GithubReading;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::document_reading::TemplateProblem;
use actionlint_workflow_documents::document_reading::TemplateProblemKind;
use actionlint_workflow_documents::file_dialects::AdditionalYamlDocuments;
use actionlint_workflow_documents::file_dialects::DialectViolation;
use actionlint_workflow_documents::lowering::ExpectedShape;
use actionlint_workflow_documents::lowering::ExpressionUsage;
use actionlint_workflow_documents::lowering::FoundShape;
use actionlint_workflow_documents::lowering::GithubAcceptance;
use actionlint_workflow_documents::lowering::InsertedCollection;
use actionlint_workflow_documents::lowering::LooseMappingDefinition;
use actionlint_workflow_documents::lowering::LoweringProblem;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::lowering::ValueDomain;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::MappingPosition;
use actionlint_workflow_documents::model::PermissionScope;
use actionlint_workflow_documents::model::UnknownUsesReason;
use actionlint_yaml_syntax::BlockScalarChompingIndicator;
use actionlint_yaml_syntax::BlockScalarHeader;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::ScalarStyle;

use crate::mapping_position_names::mapping_position_name;
use crate::syntax_check::lowering_problem;
use crate::syntax_check::template_problem;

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
            stated("invalid-template", "a key can't be a list or a mapping"),
        ),
        (
            TemplateProblemKind::RecursiveAlias {
                anchor_span: span(),
            },
            stated("invalid-template", "alias refers to itself"),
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
                "a plain value is always a string, it can't have another YAML tag",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::SingleQuoted,
            },
            stated(
                "invalid-scalar-tag",
                "a single-quoted value is always a string, it can't have another YAML tag",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::DoubleQuoted,
            },
            stated(
                "invalid-scalar-tag",
                "a double-quoted value is always a string, it can't have another YAML tag",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Literal(block),
            },
            stated(
                "invalid-scalar-tag",
                "a literal block value is always a string, it can't have another YAML tag",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Folded(block),
            },
            stated(
                "invalid-scalar-tag",
                "a folded block value is always a string, it can't have another YAML tag",
            ),
        ),
        (
            TemplateProblemKind::UnsupportedScalarTag {
                resolved_tag: Some("!custom".to_owned()),
            },
            stated(
                "invalid-scalar-tag",
                "GitHub doesn't know YAML tag !custom, it reads !!str, !!bool, !!int, !!float and !!null",
            ),
        ),
        (
            TemplateProblemKind::UnsupportedScalarTag { resolved_tag: None },
            stated(
                "invalid-scalar-tag",
                "no %TAG line declares the prefix of this YAML tag",
            ),
        ),
    ];
    for (kind, expected) in cases {
        similar_asserts::assert_eq!(actual: template(kind), expected: expected);
    }
    let tag_kinds = [
        (CoreSchemaScalarKind::Null, "null"),
        (CoreSchemaScalarKind::Boolean, "a boolean"),
        (CoreSchemaScalarKind::Integer, "an integer"),
        (
            CoreSchemaScalarKind::FloatingPoint,
            "a floating-point number",
        ),
        (CoreSchemaScalarKind::String, "a string"),
    ];
    for (tag_kind, name) in tag_kinds {
        similar_asserts::assert_eq!(
            actual: template(TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind }),
            expected: (
                "invalid-scalar-tag",
                DiagnosticWording::stating(format!("this value is not {name}, its YAML tag says it is"))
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
                "unknown key \"nmae\" in a job",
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
            stated("unknown-key", "GitHub ignores key \"extra\" in branding"),
        ),
        (
            LoweringProblemKind::MissingRequiredKey {
                key: "runs",
                position: MappingPosition::ActionManifestRoot,
            },
            stated("missing-required-key", "the action manifest needs \"runs\""),
        ),
        (
            LoweringProblemKind::MissingOneOfKeys {
                keys: &["run", "uses"],
                position: MappingPosition::UndeterminedCompositeStep,
            },
            stated(
                "missing-one-of-keys",
                "a step of a composite action needs one of \"run\", \"uses\"",
            ),
        ),
        (
            LoweringProblemKind::AmbiguousStepKind {
                keys: vec!["run", "uses"],
                position: MappingPosition::UndeterminedStep,
            },
            stated(
                "ambiguous-step-kind",
                "a step can only have one of \"run\", \"uses\"",
            ),
        ),
        (
            LoweringProblemKind::EmptyString,
            stated("empty-string", "this is empty"),
        ),
        (
            LoweringProblemKind::DuplicateKey {
                key: "name".to_owned(),
                first_occurrence: span(),
            },
            stated("duplicate-key", "\"name\" is already set above"),
        ),
        (
            LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
            stated(
                "container-image-without-docker-prefix",
                "docker:// is missing before the image name",
            ),
        ),
        (
            LoweringProblemKind::UnknownEvent {
                name: "pullreq".to_owned(),
            },
            stated("unknown-event", "unknown event \"pullreq\""),
        ),
        (
            LoweringProblemKind::AdditionalYamlDocument {
                handling: AdditionalYamlDocuments::IgnoredAfterTheFirst,
            },
            stated_with_help(
                "additional-yaml-document",
                "GitHub reads only the first YAML document and ignores everything from this \"---\" on",
                "remove this document or move it to its own file",
            ),
        ),
        (
            LoweringProblemKind::AdditionalYamlDocument {
                handling: AdditionalYamlDocuments::RejectTheFile,
            },
            stated_with_help(
                "additional-yaml-document",
                "an action file with a second YAML document fails every step that uses it",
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
        (FoundShape::Sequence, "a list"),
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
                            "this value is {name}, it must be a mapping or a list or a string or a boolean or a number or null"
                        ),
                    ),
                )
            })
            .collect::<Vec<_>>()
    );
    let usages = [
        (ExpressionUsage::Value, "this can't be an expression"),
        (
            ExpressionUsage::MappingKey,
            "a key in this mapping can't be an expression",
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
            "an action file can't use YAML anchors",
        ),
        (
            DialectViolation::AliasNotSupported,
            DocumentKind::ActionManifest,
            "file-dialect-violation",
            "an action file can't use YAML aliases",
        ),
        (
            DialectViolation::MergeKeyNotSupported,
            DocumentKind::ActionManifest,
            "file-dialect-violation",
            "an action file can't use YAML merge keys",
        ),
        (
            DialectViolation::MergeKeyNotSupported,
            DocumentKind::Workflow,
            "file-dialect-violation",
            "a workflow file can't use YAML merge keys",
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
        (ValueDomain::PermissionsShorthand, "permissions"),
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
        (ValueDomain::ConcurrencyQueue, "queue"),
        (ValueDomain::CacheMode, "cache-mode"),
        (ValueDomain::ActionRuntime, "runs.using"),
        (ValueDomain::CalledWorkflowSecrets, "secrets"),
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
                &format!("{name} can't be \"x\", use one of \"a\", \"b\"")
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
                "runs.using can't be \"python3\", use one of \"composite\", \"docker\""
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
        (UnknownUsesReason::Empty, "\"uses\" is empty"),
        (
            UnknownUsesReason::ContainsExpression,
            "this reference has an expression in it, GitHub doesn't allow that in uses",
        ),
        (
            UnknownUsesReason::SelfRepositoryPathWithRef,
            "this reference is in this repository, leave out the @ref",
        ),
        (
            UnknownUsesReason::MissingRef,
            "this reference has no version, write it as owner/repo@ref",
        ),
        (
            UnknownUsesReason::RepeatedAtSign,
            "this reference has more than one \"@\"",
        ),
        (
            UnknownUsesReason::MissingOwner,
            "this reference has no owner, write it as owner/repo@ref",
        ),
        (
            UnknownUsesReason::EmptyOwnerRepositoryOrRef,
            "this reference has an empty owner, repository or ref",
        ),
        (
            UnknownUsesReason::UnusableHostUrl,
            "this reference is a URL, write it as owner/repo@ref",
        ),
        (
            UnknownUsesReason::PathDoesNotIdentifyRepository,
            "this reference has no owner and repository, write it as owner/repo@ref",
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
            "${{ insert }} can't take a mapping in \"step-env\"",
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
            "${{ insert }} can't take a list in \"step-with\"",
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
                "this value is a string, it must be a boolean"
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
