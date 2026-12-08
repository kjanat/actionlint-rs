use std::collections::BTreeSet;

use actionlint_glob_matching::{FilterPatternProblemKind, GitReferenceNameViolation};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_template_tree::{TemplateProblem, TemplateProblemKind};
use actionlint_workflow_lowering::{
    DialectViolation, DocumentKind, ExpectedShape, ExpressionUsage, FoundShape, GithubAcceptance,
    LoweringProblem, LoweringProblemKind, ValueDomain,
};
use actionlint_workflow_model::{
    MappingPosition, PermissionScope, TriggerFilterKind, UnknownUsesReason,
};
use actionlint_yaml_syntax::{
    BlockScalarChompingIndicator, BlockScalarHeader, CoreSchemaScalarKind, ScalarStyle,
};

use crate::mapping_position_names::mapping_position_name;
use crate::syntax_check::{lowering_problem, template_problem};

fn span() -> Span {
    Span::empty_at(ByteOffset::ZERO)
}

fn template(kind: TemplateProblemKind) -> (&'static str, String) {
    let (code, message) = template_problem(&TemplateProblem { span: span(), kind });
    (code.name, message)
}

fn lowering(kind: LoweringProblemKind) -> (&'static str, String) {
    let (code, message) = lowering_problem(&LoweringProblem { span: span(), kind });
    (code.name, message)
}

fn owned(code: &'static str, message: &str) -> (&'static str, String) {
    (code, message.to_owned())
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
            owned(
                "invalid-template",
                "expression opened with \"${{\" has no closing \"}}\"",
            ),
        ),
        (
            TemplateProblemKind::InsertDirectiveWithParameters { parameter_count: 2 },
            owned(
                "invalid-template",
                "${{ insert }} takes no parameters, and this one has 2",
            ),
        ),
        (
            TemplateProblemKind::InsertDirectiveWithSurroundingText,
            owned(
                "invalid-template",
                "${{ insert }} must be the whole mapping key",
            ),
        ),
        (
            TemplateProblemKind::InsertDirectiveOutsideMappingKey,
            owned(
                "invalid-template",
                "${{ insert }} can only be a mapping key",
            ),
        ),
        (
            TemplateProblemKind::NonScalarMappingKey,
            owned(
                "invalid-template",
                "mapping key is a collection; GitHub Actions accepts only scalar keys",
            ),
        ),
        (
            TemplateProblemKind::RecursiveAlias {
                anchor_span: span(),
            },
            owned(
                "invalid-template",
                "alias refers to a node that contains the alias",
            ),
        ),
        (
            TemplateProblemKind::RunnerYamlEventLimitExceeded { limit: 10 },
            owned(
                "template-limit-exceeded",
                "document expands to more than 10 YAML events, the runner's limit",
            ),
        ),
        (
            TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit: 3 },
            owned(
                "template-limit-exceeded",
                "document nests deeper than 3 levels after aliases expand",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Plain,
            },
            owned(
                "invalid-scalar-tag",
                "a tag on a plain scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::SingleQuoted,
            },
            owned(
                "invalid-scalar-tag",
                "a tag on a single-quoted scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::DoubleQuoted,
            },
            owned(
                "invalid-scalar-tag",
                "a tag on a double-quoted scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Literal(block),
            },
            owned(
                "invalid-scalar-tag",
                "a tag on a literal block scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::TagNotAllowedOnScalarStyle {
                style: ScalarStyle::Folded(block),
            },
            owned(
                "invalid-scalar-tag",
                "a tag on a folded block scalar is not allowed",
            ),
        ),
        (
            TemplateProblemKind::UnsupportedScalarTag {
                resolved_tag: Some("!custom".to_owned()),
            },
            owned(
                "invalid-scalar-tag",
                "tag !custom is not a YAML core schema scalar tag",
            ),
        ),
        (
            TemplateProblemKind::UnsupportedScalarTag { resolved_tag: None },
            owned("invalid-scalar-tag", "tag cannot be resolved"),
        ),
    ];
    for (kind, expected) in cases {
        assert_eq!(template(kind), expected);
    }
    let tag_kinds = [
        (CoreSchemaScalarKind::Null, "null"),
        (CoreSchemaScalarKind::Boolean, "boolean"),
        (CoreSchemaScalarKind::Integer, "integer"),
        (CoreSchemaScalarKind::FloatingPoint, "floating-point"),
        (CoreSchemaScalarKind::String, "string"),
    ];
    for (tag_kind, name) in tag_kinds {
        assert_eq!(
            template(TemplateProblemKind::ScalarValueDoesNotMatchTag { tag_kind }),
            (
                "invalid-scalar-tag",
                format!("scalar does not match its {name} tag")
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
                acceptance: GithubAcceptance::Rejected,
            },
            owned(
                "unknown-key",
                "key \"nmae\" is unknown in a job; valid keys are \"name\"",
            ),
        ),
        (
            LoweringProblemKind::UnknownKey {
                key: "extra".to_owned(),
                position: MappingPosition::Branding,
                valid_keys: &[],
                acceptance: GithubAcceptance::Ignored,
            },
            owned(
                "ignored-unknown-key",
                "key \"extra\" is unknown in branding, and GitHub Actions ignores it",
            ),
        ),
        (
            LoweringProblemKind::MissingRequiredKey {
                key: "runs",
                position: MappingPosition::ActionManifestRoot,
            },
            owned(
                "missing-required-key",
                "The action manifest needs key \"runs\"",
            ),
        ),
        (
            LoweringProblemKind::MissingOneOfKeys {
                keys: &["run", "uses"],
                position: MappingPosition::UndeterminedCompositeStep,
            },
            owned(
                "missing-one-of-keys",
                "A step of a composite action needs one of the keys \"run\", \"uses\"",
            ),
        ),
        (
            LoweringProblemKind::AmbiguousStepKind {
                keys: vec!["run", "uses"],
                position: MappingPosition::UndeterminedStep,
            },
            owned(
                "ambiguous-step-kind",
                "step has the keys \"run\", \"uses\", and a step takes exactly one of them",
            ),
        ),
        (
            LoweringProblemKind::EmptyString,
            owned(
                "empty-string",
                "value is an empty string, and this key needs text",
            ),
        ),
        (
            LoweringProblemKind::DuplicateKey {
                key: "name".to_owned(),
                first_occurrence: span(),
            },
            owned(
                "duplicate-key",
                "key \"name\" appears earlier in this mapping",
            ),
        ),
        (
            LoweringProblemKind::ContainerImageNeitherDockerfileNorRegistry,
            owned(
                "invalid-container-image",
                "runs.image names neither \"Dockerfile\" nor a docker:// registry image",
            ),
        ),
    ];
    for (kind, expected) in cases {
        assert_eq!(lowering(kind), expected);
    }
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
    for (found, name) in found_shapes {
        assert_eq!(
            lowering(LoweringProblemKind::WrongValueShape {
                expected: EXPECTED_SHAPES,
                found,
            }),
            (
                "wrong-value-shape",
                format!(
                    "value is {name}; expected a mapping or a sequence or a string or a boolean or a number or null"
                )
            )
        );
    }
    for (usage, message) in [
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
    ] {
        assert_eq!(
            lowering(LoweringProblemKind::ExpressionNotAllowed { usage }),
            owned("expression-not-allowed", message)
        );
    }
    for (violation, document, message) in [
        (
            DialectViolation::AnchorNotSupported,
            DocumentKind::ActionManifest,
            "GitHub Actions rejects YAML anchors in an action manifest",
        ),
        (
            DialectViolation::AliasNotSupported,
            DocumentKind::ActionManifest,
            "GitHub Actions rejects YAML aliases in an action manifest",
        ),
        (
            DialectViolation::MergeKeyNotSupported,
            DocumentKind::Workflow,
            "GitHub Actions rejects YAML merge keys in a workflow file",
        ),
    ] {
        assert_eq!(
            lowering(LoweringProblemKind::DialectViolation {
                violation,
                document
            }),
            owned("file-dialect-violation", message)
        );
    }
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
        (ValueDomain::ActionRuntime, "runs.using value"),
        (ValueDomain::BrandingColor, "branding color"),
        (ValueDomain::CalledWorkflowSecrets, "secrets value"),
    ];
    for (domain, name) in domains {
        assert_eq!(
            lowering(LoweringProblemKind::DisallowedValue {
                domain,
                found: "x".to_owned(),
                allowed: &["a", "b"],
            }),
            (
                "disallowed-value",
                format!("{name} \"x\" is not one of \"a\", \"b\"")
            )
        );
    }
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
            UnknownUsesReason::SurroundingWhitespace,
            "uses value starts or ends with whitespace",
        ),
        (
            UnknownUsesReason::SelfRepositoryPathWithRef,
            "a $/ reference names a path in the same revision and takes no @ref",
        ),
        (
            UnknownUsesReason::EmptyContainerImage,
            "docker:// reference names no image",
        ),
        (
            UnknownUsesReason::EmptyBuiltinName,
            "builtin: reference names no action",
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
        assert_eq!(
            lowering(LoweringProblemKind::InvalidUsesReference { reason }),
            owned("invalid-uses-reference", message)
        );
    }
}

#[test]
fn filter_pattern_problems_name_characters_by_code_point() {
    let filters = [
        (TriggerFilterKind::Branches, "branches"),
        (TriggerFilterKind::BranchesIgnore, "branches-ignore"),
        (TriggerFilterKind::Tags, "tags"),
        (TriggerFilterKind::TagsIgnore, "tags-ignore"),
        (TriggerFilterKind::Paths, "paths"),
        (TriggerFilterKind::PathsIgnore, "paths-ignore"),
        (TriggerFilterKind::Names, "names"),
        (TriggerFilterKind::Versions, "versions"),
        (TriggerFilterKind::Workflows, "workflows"),
    ];
    for (filter, name) in filters {
        assert_eq!(
            lowering(LoweringProblemKind::InvalidFilterPattern {
                filter,
                problem: FilterPatternProblemKind::EmptyPattern,
            }),
            ("invalid-filter-pattern", format!("{name} pattern is empty"))
        );
    }
    let problems = [
        (
            FilterPatternProblemKind::NothingAfterNegation,
            "has nothing after \"!\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::ZeroOrOnceWithoutPrecedingCharacter,
            "has \"?\" without a character before it".to_owned(),
        ),
        (
            FilterPatternProblemKind::OneOrMoreWithoutPrecedingCharacter,
            "has \"+\" without a character before it".to_owned(),
        ),
        (
            FilterPatternProblemKind::LineBreakInPattern {
                character: '\u{2028}',
            },
            "contains the line break U+2028".to_owned(),
        ),
        (
            FilterPatternProblemKind::EmptyCharacterClass,
            "has an empty character class".to_owned(),
        ),
        (
            FilterPatternProblemKind::UnterminatedCharacterClass,
            "has a character class without \"]\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::InvalidCharacterClassMember {
                character: '\u{200B}',
            },
            "has U+200B in a character class".to_owned(),
        ),
        (
            FilterPatternProblemKind::MissingRangeEnd,
            "has a character range without an end".to_owned(),
        ),
        (
            FilterPatternProblemKind::RangeEndsOfDifferentKinds {
                first: 'a',
                last: '9',
            },
            "has the range U+0061-U+0039 between characters of different kinds".to_owned(),
        ),
        (
            FilterPatternProblemKind::ReversedRange {
                first: 'z',
                last: 'a',
            },
            "has the range U+007A-U+0061 with its start after its end".to_owned(),
        ),
        (
            FilterPatternProblemKind::SingleCharacterClass,
            "has a character class with one character".to_owned(),
        ),
        (
            FilterPatternProblemKind::LeadingOrTrailingSpace,
            "starts or ends with a space".to_owned(),
        ),
        (
            FilterPatternProblemKind::DotSegment,
            "has a \".\" or \"..\" path segment".to_owned(),
        ),
        (
            FilterPatternProblemKind::LeadingSlash,
            "starts with \"/\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::ConsecutiveSlashes,
            "has consecutive \"/\"".to_owned(),
        ),
        (
            FilterPatternProblemKind::TrailingSlash,
            "ends with \"/\"".to_owned(),
        ),
    ];
    for (problem, description) in problems {
        assert_eq!(
            lowering(LoweringProblemKind::InvalidFilterPattern {
                filter: TriggerFilterKind::Paths,
                problem,
            }),
            (
                "invalid-filter-pattern",
                format!("paths pattern {description}")
            )
        );
    }
    let violations = [
        (
            GitReferenceNameViolation::UnescapableBackslash,
            "cannot contain a backslash",
        ),
        (
            GitReferenceNameViolation::ForbiddenCharacter,
            "cannot contain this character",
        ),
        (
            GitReferenceNameViolation::EscapedBackslash,
            "cannot contain an escaped backslash",
        ),
        (
            GitReferenceNameViolation::ControlCharacter,
            "cannot contain control characters",
        ),
        (
            GitReferenceNameViolation::ConsecutiveDots,
            "cannot contain \"..\"",
        ),
        (GitReferenceNameViolation::AtBrace, "cannot contain \"@{\""),
        (
            GitReferenceNameViolation::LeadingSlash,
            "cannot start with \"/\"",
        ),
        (
            GitReferenceNameViolation::ConsecutiveSlashes,
            "cannot contain consecutive \"/\"",
        ),
        (
            GitReferenceNameViolation::TrailingSlashOrDot,
            "cannot end with \"/\" or \".\"",
        ),
        (
            GitReferenceNameViolation::ComponentStartsWithDot,
            "cannot have a component that starts with \".\"",
        ),
        (
            GitReferenceNameViolation::ComponentEndsWithLock,
            "cannot have a component that ends with \".lock\"",
        ),
    ];
    for (violation, description) in violations {
        assert_eq!(
            lowering(LoweringProblemKind::InvalidFilterPattern {
                filter: TriggerFilterKind::Tags,
                problem: FilterPatternProblemKind::InvalidGitReferenceNameCharacter {
                    character: '\u{7}',
                    violation,
                },
            }),
            (
                "invalid-filter-pattern",
                format!("tags pattern has U+0007, and Git reference names {description}")
            )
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
    let names: BTreeSet<&str> = positions.into_iter().map(mapping_position_name).collect();
    assert_eq!(names.len(), positions.len());
    assert!(names.iter().all(|name| !name.is_empty()));
}

#[test]
fn an_empty_position_name_capitalizes_to_nothing() {
    assert_eq!(crate::syntax_check::capitalized(""), "");
    assert_eq!(crate::syntax_check::capitalized("a job"), "A job");
}
