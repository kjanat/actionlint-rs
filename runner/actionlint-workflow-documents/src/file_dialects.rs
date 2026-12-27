use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::YamlDocument;

use crate::lowering::LoweringProblem;
use crate::lowering::LoweringProblemKind;
use crate::model::DocumentKind;
use crate::template_tree::KeyComparison;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlFeatureSupport {
    Supported,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyCaseRule {
    pub property_names: KeyComparison,
    pub duplicate_detection: KeyComparison,
    pub action_input_metadata: KeyComparison,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdditionalYamlDocuments {
    IgnoredAfterTheFirst,
    RejectTheFile,
}

/// What GitHub makes of whitespace before the first or after the last `${{ }}` in the `if` of a
/// job or step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhitespaceAtTheEndsOfACondition {
    Ignored,
    PartOfTheText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceOfDialectFact {
    MeasuredOnGithub,
    RunnerOutput,
    RunnerSource { file: &'static str, line: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialectFactWithItsSource<T> {
    pub value: T,
    pub runner_version: &'static str,
    pub source: SourceOfDialectFact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileDialect {
    pub document: DocumentKind,
    pub anchors_and_aliases: DialectFactWithItsSource<YamlFeatureSupport>,
    pub(crate) key_case: DialectFactWithItsSource<KeyCaseRule>,
    pub additional_yaml_documents: DialectFactWithItsSource<AdditionalYamlDocuments>,
    pub template_nesting_depth_limit: DialectFactWithItsSource<usize>,
    pub(crate) whitespace_at_the_ends_of_a_condition:
        DialectFactWithItsSource<WhitespaceAtTheEndsOfACondition>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialectViolation {
    AnchorNotSupported,
    AliasNotSupported,
    MergeKeyNotSupported,
}

const RUNNER_SOURCE_VERSION: &str = "2.337.0";

const GITHUB_PROBE_DATE: &str = "github.com on 2026-12-08";

const GITHUB_CONDITION_PROBE_DATE: &str = "github.com on 2026-12-25";

const KEY_CASE_RULE: KeyCaseRule = KeyCaseRule {
    property_names: KeyComparison::Exact,
    duplicate_detection: KeyComparison::AsciiCaseInsensitive,
    action_input_metadata: KeyComparison::AsciiCaseInsensitive,
};

/// In the runner, property lookup is ordinal, duplicate detection ignores case, and input metadata
/// ignores case.
///
/// - Property lookup: [`MappingDefinition.cs`, line 72][property-lookup]
/// - Duplicate detection: [`TemplateReader.cs`, line 182][duplicate-detection]
/// - Input metadata: [`ActionManifestManager.cs`, line 535][input-metadata]
///
/// [property-lookup]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/Schema/MappingDefinition.cs#L72
/// [duplicate-detection]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L182
/// [input-metadata]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManifestManager.cs#L535
const KEY_CASE_SOURCE: SourceOfDialectFact = SourceOfDialectFact::RunnerSource {
    file: "src/Sdk/WorkflowParser/ObjectTemplating/Schema/MappingDefinition.cs",
    line: 72,
};

/// The runner reads a workflow with a `MaxDepth` of 50.
///
/// - [`ParseOptions.cs`, line 29][maximum-depth]
///
/// [maximum-depth]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ParseOptions.cs#L29
const WORKFLOW_TEMPLATE_NESTING_DEPTH_LIMIT: DialectFactWithItsSource<usize> =
    DialectFactWithItsSource {
        value: 50,
        runner_version: RUNNER_SOURCE_VERSION,
        source: SourceOfDialectFact::RunnerSource {
            file: "src/Sdk/WorkflowParser/ParseOptions.cs",
            line: 29,
        },
    };

/// The runner reads an action manifest with a `maxDepth` of 100.
///
/// - [`ActionManifestManager.cs`, line 313][maximum-depth]
///
/// [maximum-depth]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManifestManager.cs#L313
const ACTION_MANIFEST_TEMPLATE_NESTING_DEPTH_LIMIT: DialectFactWithItsSource<usize> =
    DialectFactWithItsSource {
        value: 100,
        runner_version: RUNNER_SOURCE_VERSION,
        source: SourceOfDialectFact::RunnerSource {
            file: "src/Runner.Worker/ActionManifestManager.cs",
            line: 313,
        },
    };

/// ```yaml
/// if: "${{ false }} "  # runs 51732406199 and 51735184960 skipped the step and the job
/// if: " ${{ false }}"  # run 51735185057 skipped the step
/// if: |                # run 51735185138 skipped the step
///   ${{ false }}
/// if: "${{ true }} "   # run 51735185473 ran the step
/// ```
///
/// The published sources disagree. The language service says that GitHub trims `if`:
/// [`validate.ts`, line 789][trimmed-fields]. The template reader keeps the whitespace as text
/// and reads `" ${{ 'false' }} "` as a true string: [`TemplateReader.cs`, lines 582 to
/// 627][format-call]. The runs above agree with the language service.
///
/// No run measured whitespace other than one space or one line feed, or whitespace around one
/// string literal.
///
/// [trimmed-fields]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/languageservice/src/validate.ts#L789
/// [format-call]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L582-L627
const WORKFLOW_WHITESPACE_AT_THE_ENDS_OF_A_CONDITION: DialectFactWithItsSource<
    WhitespaceAtTheEndsOfACondition,
> = DialectFactWithItsSource {
    value: WhitespaceAtTheEndsOfACondition::Ignored,
    runner_version: GITHUB_CONDITION_PROBE_DATE,
    source: SourceOfDialectFact::MeasuredOnGithub,
};

/// Run 51735185167 ran the step of a composite action under `"${{ false }} "`.
const ACTION_MANIFEST_WHITESPACE_AT_THE_ENDS_OF_A_CONDITION: DialectFactWithItsSource<
    WhitespaceAtTheEndsOfACondition,
> = DialectFactWithItsSource {
    value: WhitespaceAtTheEndsOfACondition::PartOfTheText,
    runner_version: GITHUB_CONDITION_PROBE_DATE,
    source: SourceOfDialectFact::MeasuredOnGithub,
};

pub const WORKFLOW_DIALECT: FileDialect = FileDialect {
    document: DocumentKind::Workflow,
    anchors_and_aliases: DialectFactWithItsSource {
        value: YamlFeatureSupport::Supported,
        runner_version: RUNNER_SOURCE_VERSION,
        source: SourceOfDialectFact::RunnerSource {
            file: "src/Sdk/WorkflowParser/Conversion/YamlTemplateLoader.cs",
            line: 94,
        },
    },
    key_case: DialectFactWithItsSource {
        value: KEY_CASE_RULE,
        runner_version: RUNNER_SOURCE_VERSION,
        source: KEY_CASE_SOURCE,
    },
    additional_yaml_documents: DialectFactWithItsSource {
        value: AdditionalYamlDocuments::IgnoredAfterTheFirst,
        runner_version: GITHUB_PROBE_DATE,
        source: SourceOfDialectFact::MeasuredOnGithub,
    },
    template_nesting_depth_limit: WORKFLOW_TEMPLATE_NESTING_DEPTH_LIMIT,
    whitespace_at_the_ends_of_a_condition: WORKFLOW_WHITESPACE_AT_THE_ENDS_OF_A_CONDITION,
};

pub const ACTION_MANIFEST_DIALECT: FileDialect = FileDialect {
    document: DocumentKind::ActionManifest,
    anchors_and_aliases: DialectFactWithItsSource {
        value: YamlFeatureSupport::Unsupported,
        runner_version: "2.338.0",
        source: SourceOfDialectFact::RunnerOutput,
    },
    key_case: DialectFactWithItsSource {
        value: KEY_CASE_RULE,
        runner_version: RUNNER_SOURCE_VERSION,
        source: KEY_CASE_SOURCE,
    },
    additional_yaml_documents: DialectFactWithItsSource {
        value: AdditionalYamlDocuments::RejectTheFile,
        runner_version: RUNNER_SOURCE_VERSION,
        source: SourceOfDialectFact::RunnerSource {
            file: "src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs",
            line: 176,
        },
    },
    template_nesting_depth_limit: ACTION_MANIFEST_TEMPLATE_NESTING_DEPTH_LIMIT,
    whitespace_at_the_ends_of_a_condition: ACTION_MANIFEST_WHITESPACE_AT_THE_ENDS_OF_A_CONDITION,
};

pub fn file_dialect(document: DocumentKind) -> &'static FileDialect {
    match document {
        DocumentKind::Workflow => &WORKFLOW_DIALECT,
        DocumentKind::ActionManifest => &ACTION_MANIFEST_DIALECT,
    }
}

/// Whether GitHub rejects a file of one kind that holds a YAML syntax problem with this verdict.
///
/// The workflow service reads a workflow file, and the runner's YamlDotNet reads an action
/// manifest.
pub fn github_rejects_the_file_for_a_yaml_syntax_problem(
    verdict: GithubYamlVerdict,
    document: DocumentKind,
) -> bool {
    match (verdict, document) {
        (
            GithubYamlVerdict::RejectsTheFile,
            DocumentKind::Workflow | DocumentKind::ActionManifest,
        )
        | (
            GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts,
            DocumentKind::ActionManifest,
        ) => true,
        (GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts, DocumentKind::Workflow)
        | (
            GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
            | GithubYamlVerdict::AcceptsLikeTheYamlSpecification,
            DocumentKind::Workflow | DocumentKind::ActionManifest,
        ) => false,
    }
}

pub(crate) fn check_anchors_and_aliases(
    dialect: &FileDialect,
    document: &YamlDocument,
    problems: &mut Vec<LoweringProblem>,
) {
    if dialect.anchors_and_aliases.value == YamlFeatureSupport::Supported {
        return;
    }
    let violation = |span, violation| LoweringProblem {
        span,
        kind: LoweringProblemKind::DialectViolation {
            violation,
            document: dialect.document,
        },
    };
    problems.extend(
        document.anchor_definitions.iter().map(|definition| {
            violation(definition.anchor_span, DialectViolation::AnchorNotSupported)
        }),
    );
    let mut pending = vec![&document.root];
    while let Some(node) = pending.pop() {
        push_children(node, &mut pending);
        if let NodeKind::Alias(_) = node.kind {
            problems.push(violation(node.span, DialectViolation::AliasNotSupported));
        }
    }
}

fn push_children<'yaml>(node: &'yaml Node, pending: &mut Vec<&'yaml Node>) {
    match &node.kind {
        NodeKind::Sequence(sequence) => pending.extend(sequence.items.iter()),
        NodeKind::Mapping(mapping) => pending.extend(
            mapping
                .entries
                .iter()
                .flat_map(|entry| [&entry.key, &entry.value]),
        ),
        NodeKind::Scalar(_) | NodeKind::Alias(_) | NodeKind::Omitted(_) => {}
    }
}
