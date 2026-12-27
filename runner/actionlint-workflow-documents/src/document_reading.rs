use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::YamlStream;
use actionlint_yaml_syntax::YamlSyntaxProblem;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::parse_yaml;

use crate::file_dialects::check_anchors_and_aliases;
use crate::file_dialects::file_dialect;
use crate::file_dialects::github_rejects_the_file_for_a_yaml_syntax_problem;
use crate::lowering::LoweringProblem;
use crate::lowering::lower_action_manifest;
use crate::lowering::lower_workflow;
use crate::model::Document;
use crate::model::DocumentKind;
use crate::template_tree::read_template_tree;

pub use crate::template_tree::TemplateProblem;
pub use crate::template_tree::TemplateProblemKind;

/// What GitHub reads in the text of one workflow file or action manifest.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentReading {
    /// Everything the parser read from the text, the parts that GitHub ignores included.
    pub yaml_stream: YamlStream,
    /// The typed document. `None` when GitHub reads no document from the text.
    pub model: Option<Document>,
    /// The syntax problems of `yaml_stream` up to where GitHub stops reading. Only the first one
    /// that GitHub rejects the file for, when there is one.
    pub yaml_syntax_problems: Vec<YamlSyntaxProblem>,
    pub template_problems: Vec<TemplateProblem>,
    pub lowering_problems: Vec<LoweringProblem>,
    /// The spans of the scalars that cover more than one line.
    pub multi_line_scalars: Vec<Span>,
    /// A document whose aliases pass the budget of `measure_alias_expansion` has no model, and
    /// its lowering problems are the ones that its written tree shows.
    pub first_alias_past_the_expansion_budget: Option<Span>,
}

/// Reads the text of one workflow file or action manifest as GitHub reads a file of that kind.
pub fn read_document(source: &SourceText, kind: DocumentKind) -> DocumentReading {
    let yaml_stream = parse_yaml(source);
    let yaml_syntax_problems = yaml_syntax_problems_that_github_reads(&yaml_stream, kind);
    let mut reading = DocumentReading {
        yaml_stream,
        model: None,
        yaml_syntax_problems,
        template_problems: Vec::new(),
        lowering_problems: Vec::new(),
        multi_line_scalars: Vec::new(),
        first_alias_past_the_expansion_budget: None,
    };
    if let Some(rejected) =
        first_yaml_syntax_problem_that_github_rejects(&reading.yaml_syntax_problems, kind).cloned()
    {
        reading.yaml_syntax_problems = vec![rejected];
        return reading;
    }
    let Some(yaml_document) = reading.yaml_stream.documents.first() else {
        reading.lowering_problems = vec![LoweringProblem::source_without_yaml_document()];
        return reading;
    };
    collect_multi_line_scalars(source, &yaml_document.root, &mut reading.multi_line_scalars);
    let template = read_template_tree(
        yaml_document,
        file_dialect(kind).template_nesting_depth_limit.value,
    );
    reading.template_problems = template.problems.clone();
    if kind == DocumentKind::Workflow
        && let Some(recursive) = first_recursive_alias(&template.problems)
    {
        reading.yaml_syntax_problems = Vec::new();
        reading.template_problems = vec![recursive.clone()];
        return reading;
    }
    if let Some(limit) = runner_yaml_event_limit_problem(&template.problems) {
        reading.yaml_syntax_problems = Vec::new();
        reading.template_problems = vec![limit.clone()];
        return reading;
    }
    reading.first_alias_past_the_expansion_budget = template.first_alias_past_the_expansion_budget;
    reading.model = match (reading.first_alias_past_the_expansion_budget, kind) {
        (Some(_), DocumentKind::Workflow | DocumentKind::ActionManifest) => {
            let written_tree_problems = &mut reading.lowering_problems;
            check_anchors_and_aliases(file_dialect(kind), yaml_document, written_tree_problems);
            written_tree_problems.sort_by_key(|problem| (problem.span.start(), problem.span.end()));
            None
        }
        (None, DocumentKind::Workflow) => {
            let lowered = lower_workflow(&template, &reading.yaml_stream.syntax_problems);
            reading.lowering_problems = lowered.problems;
            lowered.value.map(Document::WorkflowFile)
        }
        (None, DocumentKind::ActionManifest) => {
            let lowered = lower_action_manifest(&template);
            reading.lowering_problems = lowered.problems;
            lowered.value.map(Document::ActionManifestFile)
        }
    };
    reading
        .lowering_problems
        .extend(LoweringProblem::additional_yaml_documents(
            &reading.yaml_stream,
            kind,
        ));
    reading
}

/// GitHub stops at the first YAML syntax error of a workflow file. Run 49587896510 rejected a
/// file with "You have an error in your yaml syntax on line 9" and named no later line. The
/// runner reads an action manifest with YamlDotNet, which stops at its first error too.
///
/// The nesting depth limit and the node count limit belong to this linter, and the tree up to
/// such a limit is the tree that GitHub reads.
pub fn first_yaml_syntax_problem_that_github_rejects(
    problems: &[YamlSyntaxProblem],
    kind: DocumentKind,
) -> Option<&YamlSyntaxProblem> {
    problems
        .iter()
        .filter(|problem| {
            !matches!(
                problem.kind,
                YamlSyntaxProblemKind::NestingDepthLimitExceeded { .. }
                    | YamlSyntaxProblemKind::NodeCountLimitExceeded { .. }
            )
        })
        .filter(|problem| {
            github_rejects_the_file_for_a_yaml_syntax_problem(problem.github_verdict(), kind)
        })
        .min_by_key(|problem| problem.span.start())
}

/// GitHub reads the first document of a workflow file and ignores the later ones.
///
/// ```yaml
/// jobs:
///   probe:
///     runs-on: ubuntu-slim
///     steps:
///       - run: echo ok
/// ---
/// foo: [unclosed
/// ```
///
/// The run started. GitHub rejected the same `foo: [unclosed` inside the first document at load.
fn yaml_syntax_problems_that_github_reads(
    stream: &YamlStream,
    kind: DocumentKind,
) -> Vec<YamlSyntaxProblem> {
    let start_of_the_second_document = match (kind, stream.documents.get(1)) {
        (DocumentKind::Workflow, Some(second)) => second.span.start(),
        (DocumentKind::Workflow, None) | (DocumentKind::ActionManifest, _) => {
            return stream.syntax_problems.clone();
        }
    };
    stream
        .syntax_problems
        .iter()
        .filter(|problem| problem.span.start() < start_of_the_second_document)
        .cloned()
        .collect()
}

/// GitHub rejects a file whose YAML events pass the runner limit and reads nothing past it.
fn runner_yaml_event_limit_problem(problems: &[TemplateProblem]) -> Option<&TemplateProblem> {
    problems.iter().find(|problem| {
        matches!(
            problem.kind,
            TemplateProblemKind::RunnerYamlEventLimitExceeded { .. }
        )
    })
}

/// YamlDotNet defines an anchor when its node ends, so an alias inside that node names an anchor
/// that does not exist yet, and the reader stops there with its first error.
fn first_recursive_alias(problems: &[TemplateProblem]) -> Option<&TemplateProblem> {
    problems
        .iter()
        .filter(|problem| matches!(problem.kind, TemplateProblemKind::RecursiveAlias { .. }))
        .min_by_key(|problem| problem.span.start())
}

fn collect_multi_line_scalars(source: &SourceText, node: &Node, spans: &mut Vec<Span>) {
    match &node.kind {
        NodeKind::Scalar(_) => {
            if source
                .slice(node.span)
                .is_some_and(|text| text.contains('\n'))
            {
                spans.push(node.span);
            }
        }
        NodeKind::Sequence(sequence) => {
            for item in &sequence.items {
                collect_multi_line_scalars(source, item, spans);
            }
        }
        NodeKind::Mapping(mapping) => {
            for entry in &mapping.entries {
                collect_multi_line_scalars(source, &entry.key, spans);
                collect_multi_line_scalars(source, &entry.value, spans);
            }
        }
        NodeKind::Alias(_) | NodeKind::Omitted(_) => {}
    }
}
