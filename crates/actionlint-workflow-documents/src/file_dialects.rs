use actionlint_yaml_syntax::{GithubYamlVerdict, Node, NodeKind, YamlDocument};

use crate::lowering::{LoweringProblem, LoweringProblemKind};
use crate::model::DocumentKind;
use crate::template_tree::KeyComparison;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported,
    WhereExpressionsAreAllowed,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObservationSource {
    MeasuredOnGithub,
    RunnerOutput,
    RunnerSource { file: &'static str, line: u32 },
    GoImplementation { file: &'static str, line: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed<T> {
    pub value: T,
    pub runner_version: &'static str,
    pub source: ObservationSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileDialect {
    pub document: DocumentKind,
    pub anchors_and_aliases: Observed<Support>,
    pub merge_keys: Observed<Support>,
    pub(crate) key_case: Observed<KeyCaseRule>,
    pub expression_in_keys: Observed<Support>,
    pub additional_yaml_documents: Observed<AdditionalYamlDocuments>,
    pub template_nesting_depth_limit: Observed<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialectViolation {
    AnchorNotSupported,
    AliasNotSupported,
    MergeKeyNotSupported,
}

const RUNNER_SOURCE_VERSION: &str = "2.337.0";

const GITHUB_PROBE_DATE: &str = "github.com on 2026-12-08";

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
const KEY_CASE_SOURCE: ObservationSource = ObservationSource::RunnerSource {
    file: "src/Sdk/WorkflowParser/ObjectTemplating/Schema/MappingDefinition.cs",
    line: 72,
};

const EXPRESSION_KEY_SOURCE: ObservationSource = ObservationSource::RunnerSource {
    file: "src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs",
    line: 189,
};

const MERGE_KEY_SOURCE: ObservationSource = ObservationSource::GoImplementation {
    file: "internal/model/workflows/parser/parse.go",
    line: 448,
};

/// The runner reads a workflow with a `MaxDepth` of 50.
///
/// - [`ParseOptions.cs`, line 29][maximum-depth]
///
/// [maximum-depth]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ParseOptions.cs#L29
const WORKFLOW_TEMPLATE_NESTING_DEPTH_LIMIT: Observed<usize> = Observed {
    value: 50,
    runner_version: RUNNER_SOURCE_VERSION,
    source: ObservationSource::RunnerSource {
        file: "src/Sdk/WorkflowParser/ParseOptions.cs",
        line: 29,
    },
};

/// The runner reads an action manifest with a `maxDepth` of 100.
///
/// - [`ActionManifestManager.cs`, line 313][maximum-depth]
///
/// [maximum-depth]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManifestManager.cs#L313
const ACTION_MANIFEST_TEMPLATE_NESTING_DEPTH_LIMIT: Observed<usize> = Observed {
    value: 100,
    runner_version: RUNNER_SOURCE_VERSION,
    source: ObservationSource::RunnerSource {
        file: "src/Runner.Worker/ActionManifestManager.cs",
        line: 313,
    },
};

pub const WORKFLOW_DIALECT: FileDialect = FileDialect {
    document: DocumentKind::Workflow,
    anchors_and_aliases: Observed {
        value: Support::Supported,
        runner_version: RUNNER_SOURCE_VERSION,
        source: ObservationSource::RunnerSource {
            file: "src/Sdk/WorkflowParser/Conversion/YamlTemplateLoader.cs",
            line: 94,
        },
    },
    merge_keys: Observed {
        value: Support::Unsupported,
        runner_version: RUNNER_SOURCE_VERSION,
        source: MERGE_KEY_SOURCE,
    },
    key_case: Observed {
        value: KEY_CASE_RULE,
        runner_version: RUNNER_SOURCE_VERSION,
        source: KEY_CASE_SOURCE,
    },
    expression_in_keys: Observed {
        value: Support::WhereExpressionsAreAllowed,
        runner_version: RUNNER_SOURCE_VERSION,
        source: EXPRESSION_KEY_SOURCE,
    },
    additional_yaml_documents: Observed {
        value: AdditionalYamlDocuments::IgnoredAfterTheFirst,
        runner_version: GITHUB_PROBE_DATE,
        source: ObservationSource::MeasuredOnGithub,
    },
    template_nesting_depth_limit: WORKFLOW_TEMPLATE_NESTING_DEPTH_LIMIT,
};

pub const ACTION_MANIFEST_DIALECT: FileDialect = FileDialect {
    document: DocumentKind::ActionManifest,
    anchors_and_aliases: Observed {
        value: Support::Unsupported,
        runner_version: "2.338.0",
        source: ObservationSource::RunnerOutput,
    },
    merge_keys: Observed {
        value: Support::Unsupported,
        runner_version: RUNNER_SOURCE_VERSION,
        source: MERGE_KEY_SOURCE,
    },
    key_case: Observed {
        value: KEY_CASE_RULE,
        runner_version: RUNNER_SOURCE_VERSION,
        source: KEY_CASE_SOURCE,
    },
    expression_in_keys: Observed {
        value: Support::WhereExpressionsAreAllowed,
        runner_version: RUNNER_SOURCE_VERSION,
        source: EXPRESSION_KEY_SOURCE,
    },
    additional_yaml_documents: Observed {
        value: AdditionalYamlDocuments::RejectTheFile,
        runner_version: RUNNER_SOURCE_VERSION,
        source: ObservationSource::RunnerSource {
            file: "src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs",
            line: 176,
        },
    },
    template_nesting_depth_limit: ACTION_MANIFEST_TEMPLATE_NESTING_DEPTH_LIMIT,
};

pub const FILE_DIALECTS: [FileDialect; 2] = [WORKFLOW_DIALECT, ACTION_MANIFEST_DIALECT];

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
    if dialect.anchors_and_aliases.value == Support::Supported {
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
