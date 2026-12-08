use std::collections::BTreeMap;

use actionlint_conformance_testing::go_comparison::{
    FindingPosition, RECORDED_GO_FINDINGS_FILE, conformance_crate_directory, observe_go_comparison,
    repository_root,
};
use serde_json::{Value, json};

fn described(position: &FindingPosition, message: Option<&str>) -> Value {
    json!({
        "file": position.file,
        "line": position.line,
        "column": position.column,
        "rule": position.rule,
        "message": message,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let observed = observe_go_comparison(
        &repository_root(),
        &conformance_crate_directory().join(RECORDED_GO_FINDINGS_FILE),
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
                let message = observation
                    .go_findings
                    .iter()
                    .find(|finding| finding.position() == *position)
                    .map(|finding| finding.message.as_str());
                described(position, message)
            })
            .collect();
        let only_rust: Vec<Value> = observation
            .differences
            .only_rust
            .iter()
            .map(|position| {
                let message = observation
                    .rust_findings
                    .iter()
                    .find(|finding| finding.position == *position)
                    .map(|finding| finding.message.as_str());
                described(position, message)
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
