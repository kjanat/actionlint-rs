use actionlint_source_text::{SourceId, SourceText};
use actionlint_workflow_documents::document_reading::TemplateProblemKind;
use actionlint_workflow_documents::document_reading::{DocumentReading, read_document};
use actionlint_workflow_documents::model::{Document, DocumentKind};
use actionlint_yaml_syntax::{OmissionReason, YamlSyntaxProblemKind};
use indoc::{formatdoc, indoc};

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
