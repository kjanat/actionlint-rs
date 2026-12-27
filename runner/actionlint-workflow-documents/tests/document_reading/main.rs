use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_workflow_documents::document_reading::DocumentReading;
use actionlint_workflow_documents::document_reading::TemplateProblemKind;
use actionlint_workflow_documents::document_reading::first_yaml_syntax_problem_that_github_rejects;
use actionlint_workflow_documents::document_reading::read_document;
use actionlint_workflow_documents::file_dialects::AdditionalYamlDocuments;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_yaml_syntax::MAXIMUM_NODES_ADDED_BY_ALIASES;
use actionlint_yaml_syntax::OmissionReason;
use actionlint_yaml_syntax::ParseLimits;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::parse_yaml_with_limits;
use indoc::formatdoc;
use indoc::indoc;

fn model_kind(model: &Document) -> &'static str {
    match model {
        Document::WorkflowFile(_) => "workflow file",
        Document::ActionManifestFile(_) => "action manifest file",
    }
}

fn source_and_reading_of(kind: DocumentKind, text: &str) -> (SourceText, DocumentReading) {
    let source = SourceText::new(SourceId::new(0), "file.yml", text).unwrap();
    let reading = read_document(&source, kind);
    (source, reading)
}

fn yaml_problems_and_model_of(
    kind: DocumentKind,
    text: &str,
) -> (Vec<(YamlSyntaxProblemKind, String)>, Option<&'static str>) {
    let (source, reading) = source_and_reading_of(kind, text);
    let problems = reading
        .yaml_syntax_problems
        .iter()
        .map(|problem| {
            (
                problem.kind.clone(),
                source.slice(problem.span).unwrap_or_default().to_owned(),
            )
        })
        .collect();
    (problems, reading.model.as_ref().map(model_kind))
}

/// The workflow service accepts `:` inside a plain scalar in a flow collection, and the runner's
/// YamlDotNet rejects it in an action manifest.
#[test]
fn a_yaml_problem_drops_the_model_only_in_the_file_kind_whose_reader_rejects_it() {
    let colon_in_flow_scalar = indoc! {r#"
        name: n
        description: d
        on: push
        jobs: {}
        branding: {icon: a:b}
        runs:
          using: composite
          steps: []
    "#};
    let unused_anchor = indoc! {r#"
        on: push
        jobs: &unused {}
    "#};
    similar_asserts::assert_eq!(
        actual: [
            yaml_problems_and_model_of(DocumentKind::Workflow, colon_in_flow_scalar).1,
            yaml_problems_and_model_of(DocumentKind::ActionManifest, colon_in_flow_scalar).1,
            yaml_problems_and_model_of(DocumentKind::Workflow, unused_anchor).1,
        ],
        expected: [Some("workflow file"), None, Some("workflow file")]
    );
    similar_asserts::assert_eq!(
        actual: yaml_problems_and_model_of(DocumentKind::ActionManifest, colon_in_flow_scalar).0,
        expected: [(
            YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            ":".to_owned()
        )]
    );
}

#[derive(Debug, PartialEq, Eq)]
struct ProblemTextsAndModel {
    yaml_syntax_problems: Vec<String>,
    template_problems: Vec<String>,
    lowering_problems: Vec<String>,
    model: Option<&'static str>,
}

fn problems_and_model_of_workflow(text: &str) -> ProblemTextsAndModel {
    let (source, reading) = source_and_reading_of(DocumentKind::Workflow, text);
    let text_under = |span| source.slice(span).unwrap_or_default().to_owned();
    ProblemTextsAndModel {
        yaml_syntax_problems: reading
            .yaml_syntax_problems
            .iter()
            .map(|problem| text_under(problem.span))
            .collect(),
        template_problems: reading
            .template_problems
            .iter()
            .map(|problem| text_under(problem.span))
            .collect(),
        lowering_problems: reading
            .lowering_problems
            .iter()
            .map(|problem| text_under(problem.span))
            .collect(),
        model: reading.model.as_ref().map(model_kind),
    }
}

fn only_template_problems(template_problems: &[&str]) -> ProblemTextsAndModel {
    ProblemTextsAndModel {
        yaml_syntax_problems: Vec::new(),
        template_problems: template_problems
            .iter()
            .map(|text| (*text).to_owned())
            .collect(),
        lowering_problems: Vec::new(),
        model: None,
    }
}

#[test]
fn a_workflow_with_a_recursive_alias_keeps_the_first_such_alias_and_no_model() {
    let direct = indoc! {r#"
        on: push
        jobs:
          test:
            env: &direct [*direct, *direct]
            unknown: &unused 1
    "#};
    let indirect = indoc! {r#"
        on: push
        jobs:
          test: &outer
            env:
              inner: [*outer]
            unknown: *outer
    "#};
    similar_asserts::assert_eq!(
        actual: [
            problems_and_model_of_workflow(direct),
            problems_and_model_of_workflow(indirect),
        ],
        expected: [
            only_template_problems(&["*direct"]),
            only_template_problems(&["*outer"]),
        ]
    );
}

#[test]
fn an_action_manifest_with_recursive_aliases_keeps_every_such_alias_and_no_model() {
    let manifest = indoc! {r#"
        name: n
        description: d
        author: &loop [*loop, *loop]
        runs:
          using: composite
          steps: []
    "#};
    let (source, reading) = source_and_reading_of(DocumentKind::ActionManifest, manifest);
    let recursive_aliases: Vec<_> = reading
        .template_problems
        .iter()
        .map(|problem| {
            (
                source.slice(problem.span).unwrap_or_default(),
                matches!(problem.kind, TemplateProblemKind::RecursiveAlias { .. }),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: (recursive_aliases, reading.model.as_ref().map(model_kind)),
        expected: (vec![("*loop", true), ("*loop", true)], None)
    );
}

/// The runner fails above 50000 YAML events.
///
/// - [`YamlObjectReader.cs`, lines 420 to 425][event-limit]
///
/// [event-limit]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs#L420-L425
#[test]
fn a_workflow_beyond_the_yaml_event_limit_of_the_runner_keeps_only_that_problem_and_no_model() {
    let runner_yaml_event_limit = 50_000;
    let workflow = formatdoc!(
        r#"
            on: push
            unused: &unused 1
            env: [{}]
        "#,
        vec!["x"; runner_yaml_event_limit].join(",")
    );
    let (_, reading) = source_and_reading_of(DocumentKind::Workflow, &workflow);
    let template_problems: Vec<_> = reading
        .template_problems
        .into_iter()
        .map(|problem| problem.kind)
        .collect();
    similar_asserts::assert_eq!(
        actual: (
            reading.yaml_syntax_problems,
            template_problems,
            reading.lowering_problems,
            reading.model.as_ref().map(model_kind),
        ),
        expected: (
            vec![],
            vec![TemplateProblemKind::RunnerYamlEventLimitExceeded {
                limit: runner_yaml_event_limit
            }],
            vec![],
            None
        )
    );
}

#[test]
fn a_document_past_the_alias_expansion_budget_has_no_model_and_the_problems_of_its_written_tree() {
    let text = formatdoc!(
        r#"
            name: &written value
            uses: [{}]
            ---
            name: second document
        "#,
        vec!["*written"; MAXIMUM_NODES_ADDED_BY_ALIASES + 2].join(", ")
    );
    let read = |kind| {
        let (source, reading) = source_and_reading_of(kind, &text);
        let text_under = |span| source.slice(span).unwrap_or_default();
        let lowering_problems = reading.lowering_problems.iter();
        let mut lowering_problems: Vec<_> = lowering_problems
            .map(|problem| text_under(problem.span))
            .collect();
        lowering_problems.dedup();
        let first_alias_past_the_budget = reading.first_alias_past_the_expansion_budget;
        (
            reading.model.as_ref().map(model_kind),
            first_alias_past_the_budget
                .map(text_under)
                .map(str::to_owned),
            lowering_problems.join(" "),
        )
    };
    let alias = Some("*written".to_owned());
    similar_asserts::assert_eq!(
        actual: [read(DocumentKind::Workflow), read(DocumentKind::ActionManifest)],
        expected: [
            (None, alias.clone(), "---".to_owned()),
            (None, alias, "&written *written ---".to_owned()),
        ]
    );
}

#[test]
fn a_reading_keeps_the_comments_and_the_scalars_over_several_lines() {
    let workflow = indoc! {r#"
        on: push # trigger
        env:
          ONE_LINE: a
          TWO_LINES: |
            first
            second
    "#};
    let (source, reading) = source_and_reading_of(DocumentKind::Workflow, workflow);
    let text_under = |span| source.slice(span).unwrap_or_default();
    let comments: Vec<_> = reading
        .yaml_stream
        .comments
        .iter()
        .map(|comment| text_under(comment.span))
        .collect();
    let multi_line_scalars: Vec<_> = reading
        .multi_line_scalars
        .iter()
        .map(|span| text_under(*span))
        .collect();
    let block_scalar = indoc! {r#"
        |
            first
            second"#};
    similar_asserts::assert_eq!(
        actual: (comments, multi_line_scalars),
        expected: (vec!["# trigger"], vec![block_scalar])
    );
}

#[test]
fn a_second_yaml_document_is_a_lowering_problem_with_the_handling_of_the_document_kind() {
    let two_documents = indoc! {r#"
        on: push
        jobs: {}
        ---
        a: 1
    "#};
    let handlings_of = |kind| {
        source_and_reading_of(kind, two_documents)
            .1
            .lowering_problems
            .into_iter()
            .filter_map(|problem| {
                if let LoweringProblemKind::AdditionalYamlDocument { handling } = problem.kind {
                    Some(handling)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [DocumentKind::Workflow, DocumentKind::ActionManifest].map(handlings_of),
        expected: [
            vec![AdditionalYamlDocuments::IgnoredAfterTheFirst],
            vec![AdditionalYamlDocuments::RejectTheFile],
        ]
    );
}

/// GitHub reads the first document of a workflow file and ignores the later ones: probe
/// `2026-12-16-yaml-error-in-a-later-document`.
#[test]
fn a_yaml_error_after_the_first_document_of_a_workflow_leaves_its_problems_and_model() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
        ---
        foo: [unclosed
    "#};
    let error_in_the_first_document = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
        foo: [unclosed
    "#};
    let error_after_the_root_value = indoc! {r#"
        on: push
        steps: -
    "#};
    similar_asserts::assert_eq!(
        actual: [
            yaml_problems_and_model_of(DocumentKind::Workflow, workflow),
            yaml_problems_and_model_of(DocumentKind::Workflow, error_in_the_first_document),
            yaml_problems_and_model_of(DocumentKind::Workflow, error_after_the_root_value),
        ],
        expected: [
            (vec![], Some("workflow file")),
            (
                vec![(YamlSyntaxProblemKind::UnterminatedFlowCollection, "[".to_owned())],
                None
            ),
            (
                vec![(YamlSyntaxProblemKind::SequenceEntryNotAllowed, "-".to_owned())],
                None
            ),
        ]
    );
}

#[test]
fn a_document_beyond_a_limit_of_this_linter_keeps_its_model_up_to_the_limit() {
    let deeply_nested = formatdoc!(
        r#"
            on: push
            env: {}1{}
        "#,
        "[".repeat(300),
        "]".repeat(300)
    );
    let (problems, model) = yaml_problems_and_model_of(DocumentKind::Workflow, &deeply_nested);
    similar_asserts::assert_eq!(
        actual: (
            problems
                .into_iter()
                .map(|(kind, _)| kind)
                .collect::<Vec<_>>(),
            model
        ),
        expected: (
            vec![YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit: 256 }],
            Some("workflow file")
        )
    );
}

#[test]
fn a_document_beyond_a_limit_of_this_linter_names_the_limit_as_its_reason_for_incompleteness() {
    let deeply_nested = formatdoc!(
        r#"
            on: push
            env: {}1{}
        "#,
        "[".repeat(300),
        "]".repeat(300)
    );
    let within_the_limits = indoc! {r#"
        on: push
        env: [1]
    "#};
    similar_asserts::assert_eq!(
        actual: [
            source_and_reading_of(DocumentKind::Workflow, &deeply_nested)
                .1
                .yaml_stream
                .reasons_for_incompleteness,
            source_and_reading_of(DocumentKind::Workflow, within_the_limits)
                .1
                .yaml_stream
                .reasons_for_incompleteness,
        ],
        expected: [vec![OmissionReason::NestingDepthLimitExceeded], vec![]]
    );
}

#[test]
fn the_node_count_limit_of_this_linter_is_no_problem_that_github_rejects() {
    let text = indoc! {r#"
        on: push
        env: 1
    "#};
    let source = SourceText::new(SourceId::new(0), "file.yml", text).unwrap();
    let limits = ParseLimits {
        maximum_node_count: 2,
        ..ParseLimits::default()
    };
    let problems = parse_yaml_with_limits(&source, limits).syntax_problems;
    similar_asserts::assert_eq!(
        actual: problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        expected: [YamlSyntaxProblemKind::NodeCountLimitExceeded { limit: 2 }]
    );
    similar_asserts::assert_eq!(
        actual: [DocumentKind::Workflow, DocumentKind::ActionManifest]
            .map(|kind| first_yaml_syntax_problem_that_github_rejects(&problems, kind)),
        expected: [None, None]
    );
}

fn nesting_depth_problems(kind: DocumentKind, levels: usize) -> Vec<TemplateProblemKind> {
    let text = format!("{}x{}\n", "[".repeat(levels), "]".repeat(levels));
    source_and_reading_of(kind, &text)
        .1
        .template_problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect()
}

#[test]
fn a_workflow_nests_fifty_levels_and_an_action_manifest_nests_one_hundred() {
    let exceeded = |limit| vec![TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit }];
    let cases = [
        (DocumentKind::Workflow, 51),
        (DocumentKind::ActionManifest, 51),
        (DocumentKind::ActionManifest, 101),
    ];
    let actual: Vec<_> = cases
        .into_iter()
        .map(|(kind, levels)| ((kind, levels), nesting_depth_problems(kind, levels)))
        .collect();
    similar_asserts::assert_eq!(
        actual: actual,
        expected: [
            ((DocumentKind::Workflow, 51), exceeded(50)),
            ((DocumentKind::ActionManifest, 51), vec![]),
            ((DocumentKind::ActionManifest, 101), exceeded(100)),
        ]
    );
}
