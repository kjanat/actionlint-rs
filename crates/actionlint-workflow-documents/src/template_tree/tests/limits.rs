use crate::template_tree::LiteralScalar;
use crate::template_tree::MappingKey;
use crate::template_tree::TemplateNode;
use crate::template_tree::TemplateNodeKind;
use crate::template_tree::TemplateProblemKind;
use crate::template_tree::TemplateScalar;
use crate::template_tree::template_nodes::UnavailableReason;
use crate::template_tree::tree_reading::RUNNER_YAML_EVENT_LIMIT;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::MAXIMUM_NODES_ADDED_BY_ALIASES;
use actionlint_yaml_syntax::OmissionReason;
use actionlint_yaml_syntax::ParseLimits;
use actionlint_yaml_syntax::ScalarStyle;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use indoc::formatdoc;
use indoc::indoc;

use crate::template_tree::tests::common::Fixture;
use crate::template_tree::tests::common::NESTING_DEPTH_LIMIT;
use crate::template_tree::tests::common::span_of;
use crate::template_tree::tests::common::value;

fn flow_sequence_of(item_count: usize) -> String {
    format!("[{}]\n", vec!["x"; item_count].join(","))
}

#[test]
fn the_runner_event_limit_counts_framing_collections_and_scalars() {
    let framing_and_root_sequence = 4 + 2;
    let fitting = Fixture::new(&flow_sequence_of(
        RUNNER_YAML_EVENT_LIMIT - framing_and_root_sequence,
    ));
    similar_asserts::assert_eq!(actual: fitting.tree().problems, expected: Vec::new());

    let overflowing = Fixture::new(&flow_sequence_of(
        RUNNER_YAML_EVENT_LIMIT - framing_and_root_sequence + 1,
    ));
    let tree = overflowing.tree();
    similar_asserts::assert_eq!(
        actual: tree.problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        expected: [TemplateProblemKind::RunnerYamlEventLimitExceeded {
            limit: RUNNER_YAML_EVENT_LIMIT
        }]
    );
    let items = &tree.root.as_sequence().unwrap().items;
    let last = items.last().unwrap();
    similar_asserts::assert_eq!(
        actual: last.kind,
        expected: TemplateNodeKind::Unavailable(UnavailableReason::RunnerYamlEventLimitExceeded)
    );
    similar_asserts::assert_eq!(actual: tree.problems[0].span, expected: last.span);
    similar_asserts::assert_eq!(
        actual: overflowing.slice(items[items.len() - 2].span),
        expected: "x"
    );
    similar_asserts::assert_eq!(
        actual: items[items.len() - 2].as_scalar(),
        expected: Some(&TemplateScalar::Literal(LiteralScalar {
            value: "x",
            style: ScalarStyle::Plain,
            core_schema_kind: CoreSchemaScalarKind::String,
        }))
    );
}

#[test]
fn alias_expansion_blow_up_stops_at_the_event_limit() {
    let fan_out = |name: &str, target: &str| {
        format!(
            "{name}: &{name} [{}]\n",
            vec![format!("*{target}"); 10].join(", ")
        )
    };
    let text = formatdoc!(
        r#"
            a: &a [{}]
            {}{}{}{}tail: {{x: y}}
        "#,
        ["x"; 10].join(", "),
        fan_out("b", "a"),
        fan_out("c", "b"),
        fan_out("d", "c"),
        fan_out("e", "d"),
    );
    let fixture = Fixture::new(&text);
    let tree = fixture.tree();
    similar_asserts::assert_eq!(actual: tree.problems.len(), expected: 1);
    similar_asserts::assert_eq!(
        actual: tree.problems[0].kind,
        expected: TemplateProblemKind::RunnerYamlEventLimitExceeded {
            limit: RUNNER_YAML_EVENT_LIMIT
        }
    );
    let line_of_e = text.find("e: &e").unwrap();
    similar_asserts::assert_eq!(
        actual: (
            &text[line_of_e..tree.problems[0].span.start().to_usize()],
            fixture.slice(tree.problems[0].span)
        ),
        expected: ("e: &e [*d, *d, ", "*d")
    );
    let tail = tree.root.as_mapping().unwrap().entries.last().unwrap();
    for node in [&tail.key, &tail.value] {
        similar_asserts::assert_eq!(actual: fixture.slice(node.span), expected: fixture.slice(node.yaml.span));
        similar_asserts::assert_eq!(
            actual: node.kind,
            expected: TemplateNodeKind::Unavailable(UnavailableReason::RunnerYamlEventLimitExceeded)
        );
    }
    similar_asserts::assert_eq!(actual: fixture.slice(tail.key.span), expected: "tail");
    similar_asserts::assert_eq!(
        actual: tail.key_kind(),
        expected: MappingKey::Unavailable(&tail.key, UnavailableReason::RunnerYamlEventLimitExceeded)
    );
    similar_asserts::assert_eq!(actual: tail.key_kind().text(), expected: None);
}

#[test]
fn a_recursive_alias_counts_as_one_event_toward_the_runner_event_limit() {
    let distinct_problems_of = |aliases: usize| {
        let text = format!("&own [{}]\n", vec!["*own"; aliases].join(", "));
        let problems = Fixture::new(&text).tree().problems.into_iter();
        let mut kinds: Vec<_> = problems.map(|problem| problem.kind).collect();
        kinds.dedup();
        kinds
    };
    let anchor_span = span_of("&own", "&own");
    let recursive_alias = TemplateProblemKind::RecursiveAlias { anchor_span };
    let limit = RUNNER_YAML_EVENT_LIMIT;
    let event_limit = TemplateProblemKind::RunnerYamlEventLimitExceeded { limit };
    let framing_and_root_sequence = 4 + 2;
    let aliases_within_the_limit = limit - framing_and_root_sequence;
    similar_asserts::assert_eq!(
        actual: [aliases_within_the_limit, aliases_within_the_limit + 1].map(distinct_problems_of),
        expected: [vec![recursive_alias.clone()], vec![recursive_alias, event_limit]]
    );
}

#[test]
fn past_the_alias_expansion_budget_a_scalar_reached_through_an_alias_is_unavailable() {
    let aliases = vec!["*written"; MAXIMUM_NODES_ADDED_BY_ALIASES + 2].join(", ");
    let fixture = Fixture::new(&format!("[&written '${{{{ a.b }}}}', {aliases}]\n"));
    let tree = fixture.tree();
    let items = tree.root.as_sequence().unwrap().items.iter();
    let mut read: Vec<_> = items.map(unavailable_reason).collect();
    read.dedup();
    let first_alias_past_the_budget = tree.first_alias_past_the_expansion_budget;
    similar_asserts::assert_eq!(
        actual: (read, first_alias_past_the_budget.map(|alias| fixture.slice(alias))),
        expected: (
            vec![None, Some(UnavailableReason::AliasExpansionBudgetExceeded)],
            Some("*written")
        )
    );
}

#[test]
fn alias_expansion_depth_is_bounded() {
    let chain: Vec<String> = (1..40)
        .map(|level| format!("&a{level} [*a{}]", level - 1))
        .collect();
    let written_depth = 20;
    let text = formatdoc!(
        r#"
            chain: [&a0 [x], {}]
            deep: {}*a39, *a39{}
            after: [y]
        "#,
        chain.join(", "),
        "[".repeat(written_depth),
        "]".repeat(written_depth),
    );
    let fixture = Fixture::new(&text);
    let tree = fixture.tree();
    similar_asserts::assert_eq!(
        actual: tree.problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        expected: [TemplateProblemKind::ExpandedNestingDepthLimitExceeded {
            limit: NESTING_DEPTH_LIMIT
        }]
    );
    similar_asserts::assert_eq!(actual: fixture.slice(tree.problems[0].span), expected: "*a10");
    let after = value(&tree.root, "after");
    let after_items: Vec<_> = after
        .as_sequence()
        .unwrap()
        .items
        .iter()
        .map(|item| fixture.slice(item.span))
        .collect();
    similar_asserts::assert_eq!(
        actual: (fixture.slice(after.span), after_items),
        expected: ("[y]", vec!["y"])
    );
}

#[test]
fn the_runner_depth_limit_admits_fifty_nested_collections_and_rejects_the_fifty_first() {
    let nested_sequences = |depth: usize| format!("{}x{}\n", "[".repeat(depth), "]".repeat(depth));
    let fitting = Fixture::new(&nested_sequences(NESTING_DEPTH_LIMIT));
    similar_asserts::assert_eq!(actual: fitting.tree().problems, expected: Vec::new());

    let text = nested_sequences(NESTING_DEPTH_LIMIT + 1);
    let overflowing = Fixture::new(&text);
    let tree = overflowing.tree();
    similar_asserts::assert_eq!(
        actual: tree.problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        expected: [TemplateProblemKind::ExpandedNestingDepthLimitExceeded {
            limit: NESTING_DEPTH_LIMIT
        }]
    );
    let innermost_collection_start = NESTING_DEPTH_LIMIT;
    similar_asserts::assert_eq!(
        actual: overflowing.slice(tree.problems[0].span),
        expected: &text[innermost_collection_start..innermost_collection_start + 3]
    );
}

#[test]
fn the_runner_depth_limit_counts_mappings_like_the_matrix_fixture() {
    let mut text = String::new();
    for level in 0..NESTING_DEPTH_LIMIT {
        text.push_str(&format!("{}level-{level}:\n", "  ".repeat(level)));
    }
    text.push_str(&format!("{}leaf: x\n", "  ".repeat(NESTING_DEPTH_LIMIT)));
    let fixture = Fixture::new(&text);
    let tree = fixture.tree();
    similar_asserts::assert_eq!(
        actual: tree.problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        expected: [TemplateProblemKind::ExpandedNestingDepthLimitExceeded {
            limit: NESTING_DEPTH_LIMIT
        }]
    );
    similar_asserts::assert_eq!(actual: fixture.slice(tree.problems[0].span), expected: "leaf: x");
}

#[test]
fn nodes_omitted_by_the_yaml_parser_are_unavailable() {
    let fixture = Fixture::with_limits(
        "a: [[x]]\n",
        ParseLimits {
            maximum_nesting_depth: 2,
            ..ParseLimits::default()
        },
    );
    let tree = fixture.tree();
    let outer = value(&tree.root, "a").as_sequence().unwrap();
    similar_asserts::assert_eq!(
        actual: outer.items[0].kind,
        expected: TemplateNodeKind::Unavailable(UnavailableReason::OmittedByYamlParser(
            OmissionReason::NestingDepthLimitExceeded
        ))
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

fn unavailable_reason(node: &TemplateNode<'_>) -> Option<UnavailableReason> {
    match node.kind {
        TemplateNodeKind::Unavailable(reason) => Some(reason),
        TemplateNodeKind::Scalar(_)
        | TemplateNodeKind::Sequence(_)
        | TemplateNodeKind::Mapping(_) => None,
    }
}

#[test]
fn a_node_omitted_at_the_node_count_limit_is_unavailable() {
    let fixture = Fixture::with_limits(
        indoc! {r#"
            a: 1
            b: 2
        "#},
        ParseLimits {
            maximum_node_count: 2,
            ..ParseLimits::default()
        },
    );
    let tree = fixture.tree();
    let read: Vec<_> = tree
        .root
        .as_mapping()
        .unwrap()
        .entries
        .iter()
        .map(|entry| (entry.key_kind().text(), unavailable_reason(&entry.value)))
        .collect();
    similar_asserts::assert_eq!(
        actual: read,
        expected: [
            (Some("a"), None),
            (
                Some("b"),
                Some(UnavailableReason::OmittedByYamlParser(
                    OmissionReason::NodeCountLimitExceeded
                ))
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_mapping_key_omitted_by_the_yaml_parser_is_unavailable() {
    let fixture = Fixture::with_limits(
        indoc! {r#"
            ? [a]
            : b
        "#},
        ParseLimits {
            maximum_nesting_depth: 1,
            ..ParseLimits::default()
        },
    );
    let tree = fixture.tree();
    let entries = &tree.root.as_mapping().unwrap().entries;
    let keys: Vec<_> = entries.iter().map(|entry| entry.key_kind()).collect();
    similar_asserts::assert_eq!(
        actual: keys,
        expected: [MappingKey::Unavailable(
            &entries[0].key,
            UnavailableReason::OmittedByYamlParser(OmissionReason::NestingDepthLimitExceeded)
        )]
    );
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}

#[test]
fn a_recovered_flow_collection_is_read_as_the_parser_left_it() {
    let fixture = Fixture::new(indoc! {r#"
        on: [push, pull_request
        jobs: x
    "#});
    let yaml_problems: Vec<_> = fixture
        .stream
        .syntax_problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect();
    similar_asserts::assert_eq!(
        actual: yaml_problems,
        expected: [
            YamlSyntaxProblemKind::UnterminatedFlowCollection,
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
        ]
    );
    let tree = fixture.tree();
    let items: Vec<_> = value(&tree.root, "on")
        .as_sequence()
        .unwrap()
        .items
        .iter()
        .map(|item| fixture.slice(item.span))
        .collect();
    similar_asserts::assert_eq!(actual: items, expected: ["push", "pull_request\njobs", ": x"]);
    similar_asserts::assert_eq!(actual: tree.problems, expected: Vec::new());
}
