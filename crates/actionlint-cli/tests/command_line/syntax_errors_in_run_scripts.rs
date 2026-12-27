use std::path::Path;

use actionlint_compiled_plugin_components_for_tests::rshellcheck_plugin_component;

use crate::command_line_test_support::ScratchTree;
use crate::command_line_test_support::actionlint_in;
use crate::command_line_test_support::text;

#[test]
fn the_report_on_run_scripts_with_syntax_errors() {
    let tree = ScratchTree::in_target_directory("run-scripts-with-syntax-errors");
    let output = actionlint_in(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/command_line/fixtures/run-scripts-with-syntax-errors"),
    )
    .args([
        "check",
        "--no-config",
        "--offline",
        "--output",
        "text",
        "--cache-directory",
    ])
    .arg(tree.cache_directory())
    .arg("--plugin")
    .arg(rshellcheck_plugin_component().path())
    .arg(".github/workflows/release.yml")
    .output()
    .expect("start the actionlint binary");
    similar_asserts::assert_eq!(
        actual: format!(
            "{}{}exit code {}\n",
            text(&output.stdout),
            text(&output.stderr),
            output.status.code().unwrap(),
        ),
        expected: include_str!("fixtures/run-scripts-with-syntax-errors.txt"),
    );
}
