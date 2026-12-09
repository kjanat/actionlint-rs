use actionlint_expression_syntax::parse_expression;
use actionlint_semantic_facts::{
    TaintSource, ValueShape, tainted_values_in_rendered_text, tainted_values_reaching_result,
};

fn rendered(text: &str) -> Vec<(String, Vec<String>)> {
    let parsed = parse_expression(text);
    assert_eq!(parsed.errors, [], "{text}");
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
        assert_eq!(rendered_paths(path), [*path], "{path}");
        assert_eq!(rendered_paths(&bracketed(path, "")), [*path], "{path}");
        assert_eq!(
            rendered_paths(&path.to_ascii_uppercase()),
            [*path],
            "{path}"
        );
    }
}

#[test]
fn an_array_element_selected_by_index_reaches_the_text() {
    for path in UNTRUSTED_ARRAY_ELEMENT_PATHS {
        let indexed = path.replace(".*", "[0]");
        assert_eq!(rendered_paths(&indexed), [*path], "{indexed}");
        assert_eq!(rendered_paths(&bracketed(path, "[0]")), [*path], "{path}");
    }
}

#[test]
fn an_object_filter_renders_as_array_unless_an_index_or_join_selects_text() {
    assert_eq!(
        rendered_paths("github.event.commits.*.message"),
        Vec::<String>::new()
    );
    assert_eq!(rendered_paths("github.event.*.body"), Vec::<String>::new());
    assert_eq!(
        rendered("github.event.*.body[0]"),
        [(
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
    assert_eq!(
        rendered_paths("join(github.event.commits.*.message, ', ')"),
        ["github.event.commits.*.message"]
    );
    assert_eq!(
        rendered_paths("github.event.*.author.email[0]"),
        ["github.event.head_commit.author.email"]
    );
    assert_eq!(
        rendered_paths("github.*.commits.*.message[0]"),
        ["github.event.commits.*.message"]
    );
    assert_eq!(rendered_paths("github.*[0]"), ["github.head_ref"]);
}

#[test]
fn values_reach_the_text_through_or_format_case_and_json_functions() {
    assert_eq!(
        rendered_paths("github.event.issue.body || github.event.issue.title"),
        ["github.event.issue.body", "github.event.issue.title"]
    );
    assert_eq!(
        rendered_paths("'fallback' || github.event.issue.title"),
        Vec::<String>::new()
    );
    assert_eq!(
        rendered_paths(
            "format('{0} {1}', github.event.pages[0].page_name, github.event.issue.title)"
        ),
        ["github.event.pages.*.page_name", "github.event.issue.title"]
    );
    assert_eq!(
        rendered_paths("case(github.event_name == 'push', github.event.issue.title, 'x')"),
        ["github.event.issue.title"]
    );
    assert_eq!(
        rendered_paths("case(false, github.event.issue.title, github.head_ref)"),
        ["github.head_ref"]
    );
    assert_eq!(
        rendered_paths("toJSON(github.event.issue)"),
        ["github.event.issue"]
    );
    assert_eq!(
        rendered_paths("fromJSON(github.event.issue.body).name"),
        ["github.event.issue.body"]
    );
    assert_eq!(
        rendered_paths("fromJSON(github.event.issue.body)"),
        ["github.event.issue.body"]
    );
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
        assert_eq!(rendered(text), [], "{text}");
    }
}

#[test]
fn secrets_and_the_token_reach_the_text() {
    assert_eq!(
        rendered("secrets.TOKEN"),
        [("secrets.TOKEN".to_owned(), vec!["secrets.TOKEN".to_owned()])]
    );
    assert_eq!(rendered_paths("github.token"), ["github.token"]);
    assert_eq!(rendered_paths("github['TOKEN']"), ["github.token"]);
    assert_eq!(rendered_paths("secrets[matrix.name]"), ["secrets"]);
    assert_eq!(rendered_paths("toJSON(secrets)"), ["secrets"]);
    assert_eq!(rendered_paths("secrets"), Vec::<String>::new());
    assert_eq!(rendered_paths("secrets.TOKEN != ''"), Vec::<String>::new());
    assert_eq!(
        rendered_paths("format('{0}', secrets.A) || secrets.B"),
        ["secrets.A", "secrets.B"]
    );
}

#[test]
fn the_result_keeps_lists_and_containers_for_callers() {
    let parsed = parse_expression("github.event.commits.*.message");
    let shapes: Vec<ValueShape> = tainted_values_reaching_result(&parsed.expression)
        .into_iter()
        .map(|value| value.shape)
        .collect();
    assert_eq!(shapes, [ValueShape::ListOfText]);
    let parsed = parse_expression("github.event.pull_request");
    let shapes: Vec<ValueShape> = tainted_values_reaching_result(&parsed.expression)
        .into_iter()
        .map(|value| value.shape)
        .collect();
    assert_eq!(shapes, [ValueShape::Container]);
}
