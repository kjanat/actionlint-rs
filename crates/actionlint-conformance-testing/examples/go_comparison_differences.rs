use std::collections::BTreeMap;

use actionlint_conformance_testing::go_comparison::{
    ComparisonPlugins, FindingPosition, PluginComponentFile, RECORDED_GO_FINDINGS_FILE,
    conformance_crate_directory, observe_go_comparison, repository_root,
};
use actionlint_plugin_host::compiled_plugins_for_tests::rshellcheck_plugin_component;
use serde_json::{Value, json};

fn described(position: &FindingPosition, code: Option<&str>, message: Option<&str>) -> Value {
    json!({
        "file": position.file,
        "line": position.line,
        "column": position.column,
        "rule": position.rule,
        "code": code,
        "message": message,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let observed = observe_go_comparison(
        &repository_root(),
        &conformance_crate_directory().join(RECORDED_GO_FINDINGS_FILE),
        &ComparisonPlugins::rshellcheck(PluginComponentFile {
            path: rshellcheck_plugin_component().path(),
            bytes: rshellcheck_plugin_component().bytes(),
        }),
    )
    .map_err(|error| format!("{error:?}"))?;
    let mut differing = BTreeMap::new();
    for (input, observation) in &observed {
        if observation.differences.is_empty() {
            continue;
        }
        let only_go: Vec<Value> = observation
            .differences
            .only_go
            .iter()
            .map(|position| {
                let finding = observation
                    .go_findings
                    .iter()
                    .find(|finding| finding.position() == *position);
                described(
                    position,
                    finding.and_then(|finding| finding.code.as_deref()),
                    finding.map(|finding| finding.message.as_str()),
                )
            })
            .collect();
        let only_rust: Vec<Value> = observation
            .differences
            .only_rust
            .iter()
            .map(|coded| {
                let message = observation
                    .rust_findings
                    .iter()
                    .find(|finding| {
                        finding.position == coded.position && finding.code == coded.code
                    })
                    .map(|finding| finding.message.as_str());
                described(&coded.position, Some(&coded.code), message)
            })
            .collect();
        differing.insert(
            input.as_str(),
            json!({ "only_go": only_go, "only_rust": only_rust }),
        );
    }
    println!("{}", serde_json::to_string_pretty(&differing)?);
    Ok(())
}
