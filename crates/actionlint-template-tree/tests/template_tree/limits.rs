use actionlint_template_tree::{
    MappingKey, RUNNER_YAML_EVENT_LIMIT, TemplateNodeKind, TemplateProblemKind, UnavailableReason,
};
use actionlint_yaml_syntax::{OmissionReason, ParseLimits};

use crate::common::{Fixture, value};

fn flow_sequence_of(item_count: usize) -> String {
    format!("[{}]\n", vec!["x"; item_count].join(","))
}

#[test]
fn the_runner_event_limit_counts_framing_collections_and_scalars() {
    let framing_and_root_sequence = 4 + 2;
    let fitting = Fixture::new(&flow_sequence_of(
        RUNNER_YAML_EVENT_LIMIT - framing_and_root_sequence,
    ));
    assert!(fitting.tree().problems.is_empty());

    let overflowing = Fixture::new(&flow_sequence_of(
        RUNNER_YAML_EVENT_LIMIT - framing_and_root_sequence + 1,
    ));
    let tree = overflowing.tree();
    assert_eq!(
        tree.problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        [TemplateProblemKind::RunnerYamlEventLimitExceeded {
            limit: RUNNER_YAML_EVENT_LIMIT
        }]
    );
    let items = &tree.root.as_sequence().unwrap().items;
    let last = items.last().unwrap();
    assert_eq!(
        last.kind,
        TemplateNodeKind::Unavailable(UnavailableReason::RunnerYamlEventLimitExceeded)
    );
    assert_eq!(tree.problems[0].span, last.span);
    assert!(items[items.len() - 2].as_scalar().is_some());
}

#[test]
fn alias_expansion_blow_up_stops_at_the_event_limit() {
    let fan_out = |name: &str, target: &str| {
        format!(
            "{name}: &{name} [{}]\n",
            vec![format!("*{target}"); 10].join(", ")
        )
    };
    let text = format!(
        "a: &a [{}]\n{}{}{}{}tail: {{x: y}}\n",
        ["x"; 10].join(", "),
        fan_out("b", "a"),
        fan_out("c", "b"),
        fan_out("d", "c"),
        fan_out("e", "d"),
    );
    let fixture = Fixture::new(&text);
    let tree = fixture.tree();
    assert_eq!(tree.problems.len(), 1);
    assert_eq!(
        tree.problems[0].kind,
        TemplateProblemKind::RunnerYamlEventLimitExceeded {
            limit: RUNNER_YAML_EVENT_LIMIT
        }
    );
    assert_eq!(fixture.slice(tree.problems[0].span), "*a");
    let tail = tree.root.as_mapping().unwrap().entries.last().unwrap();
    for node in [&tail.key, &tail.value] {
        assert_eq!(fixture.slice(node.span), fixture.slice(node.yaml.span));
        assert_eq!(
            node.kind,
            TemplateNodeKind::Unavailable(UnavailableReason::RunnerYamlEventLimitExceeded)
        );
    }
    assert_eq!(fixture.slice(tail.key.span), "tail");
    assert_eq!(
        tail.key_kind(),
        MappingKey::Unavailable(&tail.key, UnavailableReason::RunnerYamlEventLimitExceeded)
    );
    assert_eq!(tail.key_kind().text(), None);
}

#[test]
fn alias_expansion_depth_is_bounded() {
    let chain: Vec<String> = (1..60)
        .map(|level| format!("&a{level} [*a{}]", level - 1))
        .collect();
    let written_depth = 200;
    let text = format!(
        "chain: [&a0 [x], {}]\ndeep: {}*a59, *a59{}\nafter: [y]\n",
        chain.join(", "),
        "[".repeat(written_depth),
        "]".repeat(written_depth),
    );
    let fixture = Fixture::new(&text);
    let tree = fixture.tree();
    let limit = ParseLimits::default().maximum_nesting_depth;
    assert_eq!(
        tree.problems
            .iter()
            .map(|problem| problem.kind.clone())
            .collect::<Vec<_>>(),
        [TemplateProblemKind::ExpandedNestingDepthLimitExceeded { limit }]
    );
    assert_eq!(fixture.slice(tree.problems[0].span), "*a4");
    assert!(value(&tree.root, "after").as_sequence().is_some());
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
    assert_eq!(
        outer.items[0].kind,
        TemplateNodeKind::Unavailable(UnavailableReason::OmittedByYamlParser(
            OmissionReason::NestingDepthLimitExceeded
        ))
    );
    assert!(tree.problems.is_empty());
}
