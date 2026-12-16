use std::env;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

const GO_RULE_CORRESPONDENCES_FILE: &str = "go_rule_correspondences.json";

fn text_field<'value>(object: &'value Value, field: &str, context: &str) -> &'value str {
    object
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or_else(|| {
            panic!("{GO_RULE_CORRESPONDENCES_FILE}: {context} lacks the text field \"{field}\"")
        })
}

fn corresponding_check(check: &Value, go_rule: &str) -> String {
    let context = format!("a check of \"{go_rule}\"");
    let rule = text_field(check, "rule", &context);
    match check.get("code") {
        None => format!("CorrespondingCheck::WholeRule {{ rule: {rule:?} }}"),
        Some(_) => {
            let code = text_field(check, "code", &context);
            format!("CorrespondingCheck::OneCode {{ rule: {rule:?}, code: {code:?} }}")
        }
    }
}

fn main() {
    println!("cargo::rerun-if-changed={GO_RULE_CORRESPONDENCES_FILE}");
    let text = fs::read_to_string(GO_RULE_CORRESPONDENCES_FILE)
        .unwrap_or_else(|error| panic!("{GO_RULE_CORRESPONDENCES_FILE}: {error}"));
    let entries: Value = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{GO_RULE_CORRESPONDENCES_FILE}: {error}"));
    let entries = entries
        .as_array()
        .unwrap_or_else(|| panic!("{GO_RULE_CORRESPONDENCES_FILE}: the file holds no array"));
    let mut expression = String::from("&[");
    for entry in entries {
        let go_rule = text_field(entry, "go_rule", "an entry");
        let checks = entry
            .get("checks")
            .and_then(Value::as_array)
            .unwrap_or_else(|| {
                panic!("{GO_RULE_CORRESPONDENCES_FILE}: \"{go_rule}\" lacks checks")
            });
        let checks: Vec<String> = checks
            .iter()
            .map(|check| corresponding_check(check, go_rule))
            .collect();
        write!(
            expression,
            "GoRuleCorrespondence {{ go_rule: {go_rule:?}, checks: &[{}] }},",
            checks.join(", ")
        )
        .unwrap_or_else(|error| panic!("{error}"));
    }
    expression.push(']');
    let output =
        PathBuf::from(env::var_os("OUT_DIR").unwrap_or_else(|| panic!("OUT_DIR is unset")))
            .join("go_rule_correspondences.rs");
    fs::write(&output, expression).unwrap_or_else(|error| panic!("{}: {error}", output.display()));
}
