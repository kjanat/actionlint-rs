use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::parse_yaml;

const WORKFLOW_FILE: &str = r#"on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      # actions/checkout@v6 downloads the repository.
      - uses: "actions/checkout@v6"
      - run: make
"#;

const OLD_PIN: &str = "actions/checkout@v6";
const NEW_PIN: &str = "actions/checkout@v7";

fn main() {
    print!("{}", workflow_file_with_the_new_pin());
}

fn workflow_file_with_the_new_pin() -> String {
    let source = SourceText::new(SourceId::new(0), "ci.yml", WORKFLOW_FILE)
        .expect("the workflow file is short");
    let yaml_stream = parse_yaml(&source);
    let old_pin_span = yaml_stream
        .documents
        .first()
        .and_then(|document| value_of_key(&document.root, "jobs"))
        .and_then(|jobs| value_of_key(jobs, "build"))
        .and_then(|job| value_of_key(job, "steps"))
        .and_then(Node::as_sequence)
        .expect("the job `build` has steps")
        .items
        .iter()
        .filter_map(|step| value_of_key(step, "uses")?.as_scalar())
        .find(|uses| uses.value == OLD_PIN)
        .and_then(|uses| uses.source_map.verbatim_source_span())
        .expect("a step uses the old pin");

    let mut rewritten = source.text().to_owned();
    rewritten.replace_range(
        old_pin_span.start().to_usize()..old_pin_span.end().to_usize(),
        NEW_PIN,
    );
    rewritten
}

fn value_of_key<'tree>(node: &'tree Node, key: &str) -> Option<&'tree Node> {
    node.as_mapping()?
        .entries
        .iter()
        .find(|entry| entry.key.as_scalar().is_some_and(|name| name.value == key))
        .map(|entry| &entry.value)
}

#[cfg(test)]
#[test]
fn the_uses_value_gets_the_new_pin_and_the_comment_keeps_the_old_one() {
    similar_asserts::assert_eq!(
        actual: workflow_file_with_the_new_pin(),
        expected: r#"on: push
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      # actions/checkout@v6 downloads the repository.
      - uses: "actions/checkout@v7"
      - run: make
"#
    );
}
