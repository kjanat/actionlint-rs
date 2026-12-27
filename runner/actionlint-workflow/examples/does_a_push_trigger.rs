use actionlint_workflow::glob::FilterPatternKind;
use actionlint_workflow::glob::FilterPatternList;
use actionlint_workflow::glob::parse_filter_pattern;

const PUSHED_BRANCH: &str = "releases/v2";
const CHANGED_PATHS: [&str; 3] = ["README.md", "src/parser/README.md", "src/parser/scanner.rs"];

fn main() {
    print!("{}", answer_for_the_push());
}

fn answer_for_the_push() -> String {
    let branches = filter_pattern_list(
        &["main", "releases/**"],
        FilterPatternKind::GitReferenceName,
    );
    let paths = filter_pattern_list(
        &["src/**", "!src/**/*.md"],
        FilterPatternKind::RepositoryFilePath,
    );

    let branch_is_selected = branches.selects(PUSHED_BRANCH);
    let selected_paths: Vec<&str> = CHANGED_PATHS
        .into_iter()
        .filter(|path| paths.selects(path))
        .collect();
    format!(
        "\
branch {PUSHED_BRANCH} is selected: {branch_is_selected}
selected paths: {}
the push triggers the workflow: {}
",
        selected_paths.join(", "),
        branch_is_selected && !selected_paths.is_empty()
    )
}

fn filter_pattern_list(patterns: &[&str], kind: FilterPatternKind) -> FilterPatternList {
    patterns
        .iter()
        .map(|pattern| parse_filter_pattern(pattern, kind).expect("the pattern has no problem"))
        .collect()
}

#[cfg(test)]
#[test]
fn the_push_triggers_through_its_branch_and_one_of_its_three_paths() {
    similar_asserts::assert_eq!(
        actual: answer_for_the_push(),
        expected: "\
branch releases/v2 is selected: true
selected paths: src/parser/scanner.rs
the push triggers the workflow: true
"
    );
}
