use std::path::Path;

use crate::command_line_test_support::{
    RSHELLCHECK_PLUGIN, ScratchTree, actionlint_in, plugin_component, text,
};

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
    .arg(plugin_component(RSHELLCHECK_PLUGIN))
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
