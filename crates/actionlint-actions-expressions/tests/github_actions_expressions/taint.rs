use actionlint_github_actions_expressions::syntax::parse_expression;
use actionlint_github_actions_expressions::taint::TaintSource;
use actionlint_github_actions_expressions::taint::ValueShape;
use actionlint_github_actions_expressions::taint::tainted_values_in_rendered_text;
use actionlint_github_actions_expressions::taint::tainted_values_reaching_result;

fn rendered(text: &str) -> Vec<(String, Vec<String>)> {
    let parsed = parse_expression(text);
    similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{text}");
    tainted_values_in_rendered_text(&parsed.expression)
        .into_iter()
        .map(|value| {
            let source_text = text
                .get(value.span.start().to_usize()..value.span.end().to_usize())
                .unwrap()
                .to_owned();
            let names = match value.source {
                TaintSource::UntrustedEventInput { paths } => paths,
                TaintSource::Secret { name } => vec![name],
            };
            (source_text, names)
        })
        .collect()
}

fn rendered_paths(text: &str) -> Vec<String> {
    rendered(text)
        .into_iter()
        .flat_map(|(_, names)| names)
        .collect()
}

/// The scalar paths of `testAllUntrustedInputs` in the Go implementation that the webhook payload
/// catalogue has.
///
/// - [`script-injection-inputs_test.go`, line 13][untrusted-inputs-test]
///
/// [untrusted-inputs-test]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/security/script-injection-inputs_test.go#L13
const UNTRUSTED_TEXT_PATHS: &[&str] = &[
    "github.event.head_commit.committer.name",
    "github.event.head_commit.committer.email",
    "github.event.workflow_run.head_branch",
    "github.event.workflow_run.display_title",
    "github.event.workflow_run.head_commit.message",
    "github.event.workflow_run.head_commit.author.name",
    "github.event.workflow_run.head_commit.author.email",
    "github.event.workflow_run.head_commit.committer.name",
    "github.event.workflow_run.head_commit.committer.email",
    "github.event.issue.title",
    "github.event.issue.body",
    "github.event.pull_request.title",
    "github.event.pull_request.body",
    "github.event.comment.body",
    "github.event.review.body",
    "github.event.head_commit.message",
    "github.event.head_commit.author.email",
    "github.event.head_commit.author.name",
    "github.event.pull_request.head.ref",
    "github.event.pull_request.head.label",
    "github.event.pull_request.head.repo.default_branch",
    "github.event.discussion.title",
    "github.event.discussion.body",
    "github.head_ref",
];

const UNTRUSTED_ARRAY_ELEMENT_PATHS: &[&str] = &[
    "github.event.commits.*.committer.name",
    "github.event.commits.*.committer.email",
    "github.event.pages.*.page_name",
    "github.event.commits.*.message",
    "github.event.commits.*.author.email",
    "github.event.commits.*.author.name",
];

fn bracketed(path: &str, element: &str) -> String {
    let mut parts = path.split('.');
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if part == "*" {
            text.push_str(element);
        } else {
            text.push_str(&format!("['{part}']"));
        }
    }
    text
}

#[test]
fn every_untrusted_text_path_reaches_the_text_in_dotted_and_bracketed_form() {
    for path in UNTRUSTED_TEXT_PATHS {
        similar_asserts::assert_eq!(actual: rendered_paths(path), expected: [*path], "{path}");
        similar_asserts::assert_eq!(actual: rendered_paths(&bracketed(path, "")), expected: [*path], "{path}");
        similar_asserts::assert_eq!(
            actual: rendered_paths(&path.to_ascii_uppercase()),
            expected: [*path],
            "{path}"
        );
    }
}

#[test]
fn an_array_element_selected_by_index_reaches_the_text() {
    for path in UNTRUSTED_ARRAY_ELEMENT_PATHS {
        let indexed = path.replace(".*", "[0]");
        similar_asserts::assert_eq!(actual: rendered_paths(&indexed), expected: [*path], "{indexed}");
        similar_asserts::assert_eq!(actual: rendered_paths(&bracketed(path, "[0]")), expected: [*path], "{path}");
    }
}

#[test]
fn an_object_filter_renders_as_array_unless_an_index_or_join_selects_text() {
    similar_asserts::assert_eq!(
        actual: rendered_paths("github.event.commits.*.message"),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(actual: rendered_paths("github.event.*.body"), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: rendered("github.event.*.body[0]"),
        expected: [(
            "github.event.*.body[0]".to_owned(),
            vec![
                "github.event.issue.body".to_owned(),
                "github.event.pull_request.body".to_owned(),
                "github.event.comment.body".to_owned(),
                "github.event.review.body".to_owned(),
                "github.event.discussion.body".to_owned(),
            ]
        )]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("join(github.event.commits.*.message, ', ')"),
        expected: ["github.event.commits.*.message"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("github.event.*.author.email[0]"),
        expected: ["github.event.head_commit.author.email"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("github.*.commits.*.message[0]"),
        expected: ["github.event.commits.*.message"]
    );
    similar_asserts::assert_eq!(actual: rendered_paths("github.*[0]"), expected: ["github.head_ref"]);
}

#[test]
fn values_reach_the_text_through_or_format_case_and_json_functions() {
    similar_asserts::assert_eq!(
        actual: rendered_paths("github.event.issue.body || github.event.issue.title"),
        expected: ["github.event.issue.body", "github.event.issue.title"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("'fallback' || github.event.issue.title"),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths(
            "format('{0} {1}', github.event.pages[0].page_name, github.event.issue.title)"
        ),
        expected: ["github.event.pages.*.page_name", "github.event.issue.title"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("case(github.event_name == 'push', github.event.issue.title, 'x')"),
        expected: ["github.event.issue.title"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("case(false, github.event.issue.title, github.head_ref)"),
        expected: ["github.head_ref"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("toJSON(github.event.issue)"),
        expected: ["github.event.issue"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("fromJSON(github.event.issue.body).name"),
        expected: ["github.event.issue.body"]
    );
    similar_asserts::assert_eq!(
        actual: rendered_paths("fromJSON(github.event.issue.body)"),
        expected: ["github.event.issue.body"]
    );
}

/// The runner evaluates neither an operand after the deciding one nor an unchosen `case()` value:
/// runs 49976527338, 49976527299, 49977279261 and 49977279374.
#[test]
fn a_constant_comparison_or_call_decides_which_operand_reaches_the_text() {
    for (text, expected) in [
        ("1 == 2 && github.head_ref", vec![]),
        ("github.head_ref && contains('a', 'b')", vec![]),
        ("1 == 1 && github.head_ref", vec!["github.head_ref"]),
        ("startsWith('ab', 'a') || github.head_ref", vec![]),
        (
            "format('{0}', '') || github.head_ref",
            vec!["github.head_ref"],
        ),
        (
            "fromJSON('false') || github.head_ref",
            vec!["github.head_ref"],
        ),
        ("case(1 == 2, github.event.issue.title, '')", vec![]),
        (
            "case(1 == 2, github.event.issue.title, github.head_ref)",
            vec!["github.head_ref"],
        ),
        (
            "case(!false, github.event.issue.title, github.head_ref)",
            vec!["github.event.issue.title"],
        ),
        (
            "case(github.ref == 'a', github.event.issue.title, github.head_ref)",
            vec!["github.event.issue.title", "github.head_ref"],
        ),
        ("success() || github.head_ref", vec!["github.head_ref"]),
        (
            "case(success(), 'a', github.head_ref)",
            vec!["github.head_ref"],
        ),
    ] {
        similar_asserts::assert_eq!(actual: rendered_paths(text), expected: expected, "{text}");
    }
}

#[test]
fn booleans_index_keys_and_string_predicates_do_not_reach_the_text() {
    for text in [
        "0",
        "true",
        "null",
        "'github.event.issue.title'",
        "matrix.foo",
        "matrix.github.event.issue.title",
        "github",
        "github.event",
        "github.event.issue",
        "github.event.commits.foo.message",
        "github.event.commits[0]",
        "github.event.commits.*.foo",
        "github.event.foo.body",
        "github[x].issue.title",
        "github.event[foo].title",
        "github.event.issue[0].title",
        "github.event[pull_request.body]",
        "github.event.issue.body.foo.bar",
        "github.event.issue.body[0]",
        "matrix.foo[github.event.issue.title]",
        "contains(github.event.issue.body, github.event.issue.title)",
        "startsWith(github.event.comment.body, 'LGTM')",
        "endsWith(github.event.pull_request.title, github.event.issue.title)",
        "contains(fromJSON(github.event.issue.body), github.event.issue.title)",
        "github.event.issue.title == 'x'",
        "!github.event.issue.title",
        "github.event.issue.title && 'safe'",
        "hashFiles(github.event.issue.title)",
        "github.event.review_comment.body",
        "github.event.workflow_run.head_repository.default_branch",
        "github.event.*.body.foo",
        "github.*.foo",
        "a.*",
    ] {
        similar_asserts::assert_eq!(actual: rendered(text), expected: [], "{text}");
    }
}

#[test]
fn secrets_and_the_token_reach_the_text() {
    similar_asserts::assert_eq!(
        actual: rendered("secrets.TOKEN"),
        expected: [("secrets.TOKEN".to_owned(), vec!["secrets.TOKEN".to_owned()])]
    );
    similar_asserts::assert_eq!(actual: rendered_paths("github.token"), expected: ["github.token"]);
    similar_asserts::assert_eq!(actual: rendered_paths("github['TOKEN']"), expected: ["github.token"]);
    similar_asserts::assert_eq!(actual: rendered_paths("secrets[matrix.name]"), expected: ["secrets"]);
    similar_asserts::assert_eq!(actual: rendered_paths("toJSON(secrets)"), expected: ["secrets"]);
    similar_asserts::assert_eq!(actual: rendered_paths("secrets"), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(actual: rendered_paths("secrets.TOKEN != ''"), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: rendered_paths("format('{0}', secrets.A) || secrets.B"),
        expected: ["secrets.A", "secrets.B"]
    );
}

#[test]
fn the_result_keeps_lists_and_containers_for_callers() {
    let parsed = parse_expression("github.event.commits.*.message");
    let shapes: Vec<ValueShape> = tainted_values_reaching_result(&parsed.expression)
        .into_iter()
        .map(|value| value.shape)
        .collect();
    similar_asserts::assert_eq!(actual: shapes, expected: [ValueShape::ListOfText]);
    let parsed = parse_expression("github.event.pull_request");
    let shapes: Vec<ValueShape> = tainted_values_reaching_result(&parsed.expression)
        .into_iter()
        .map(|value| value.shape)
        .collect();
    similar_asserts::assert_eq!(actual: shapes, expected: [ValueShape::Container]);
}

#[test]
fn a_property_or_index_of_a_computed_value_keeps_the_span_of_the_untrusted_input() {
    let cases = [
        "fromJSON(github.event.issue.body).title",
        "fromJSON(github.event.issue.body)['title']",
    ];
    similar_asserts::assert_eq!(
        actual: cases.map(|text| (text, rendered(text))).to_vec(),
        expected: cases
        .map(|text| {
            (
                text,
                vec![(
                    "github.event.issue.body".to_owned(),
                    vec!["github.event.issue.body".to_owned()],
                )],
            )
        })
        .to_vec(),
    );
}
