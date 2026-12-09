use std::collections::BTreeSet;

use actionlint_diagnostic::{Blocking, Diagnostic, Fix, IncompletenessNote, Location, Severity};
use actionlint_project_model::Project;
use actionlint_rule_api::RuleDefect;
use serde_json::{Value, json};

use crate::ProjectAnalysis;
use crate::located_text::locate;
use crate::pretty_report::{rule_defect_sentence, rule_of_defect};

const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const SARIF_VERSION: &str = "2.1.0";
const TOOL_NAME: &str = "actionlint";

/// SARIF 2.1.0 counts a column in the unit that `columnKind` names.
///
/// - `unicodeCodePoints`: [section 3.14.27, `columnKind` property][sarif-column-kind]
///
/// [sarif-column-kind]: https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html#_Toc34317511
const COLUMN_KIND: &str = "unicodeCodePoints";

/// SARIF 2.1.0 names the levels of a result.
///
/// - `error`, `warning` and `note`: [section 3.27.10, `level` property][sarif-level]
///
/// [sarif-level]: https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html#_Toc34317648
fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "note",
    }
}

fn region(project: &Project, location: Location) -> Option<Value> {
    let located = locate(project, location);
    let start = located.start?;
    let end = located.end?;
    Some(json!({
        "startLine": start.one_based_line,
        "startColumn": start.one_based_column,
        "endLine": end.one_based_line,
        "endColumn": end.one_based_column,
    }))
}

fn physical_location(project: &Project, location: Location) -> Option<Value> {
    let source = project.source(location.source)?;
    let mut physical = json!({ "artifactLocation": { "uri": source.name() } });
    if let (Some(region), Some(object)) = (region(project, location), physical.as_object_mut()) {
        object.insert("region".to_owned(), region);
    }
    Some(json!({ "physicalLocation": physical }))
}

/// SARIF 2.1.0 wants at least one artifact change in a fix and a region in every replacement.
///
/// - one or more artifact changes: [section 3.55.3, `artifactChanges` property][sarif-changes]
/// - a region object in each replacement: [section 3.57.3, `deletedRegion` property][sarif-region]
///
/// [sarif-changes]: https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html#_Toc34317884
/// [sarif-region]: https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html#_Toc34317892
fn sarif_fix(project: &Project, fix: &Fix) -> Option<Value> {
    let mut changes: Vec<(String, Vec<Value>)> = Vec::new();
    for edit in fix.edits() {
        let source = project.source(edit.location.source)?;
        let replacement = json!({
            "deletedRegion": region(project, edit.location)?,
            "insertedContent": { "text": edit.replacement },
        });
        match changes
            .iter_mut()
            .find(|(uri, _)| uri.as_str() == source.name())
        {
            Some((_, replacements)) => replacements.push(replacement),
            None => changes.push((source.name().to_owned(), vec![replacement])),
        }
    }
    Some(json!({
        "description": { "text": fix.title() },
        "artifactChanges": changes
            .into_iter()
            .map(|(uri, replacements)| json!({
                "artifactLocation": { "uri": uri },
                "replacements": replacements,
            }))
            .collect::<Vec<_>>(),
    }))
}

fn properties(diagnostic: &Diagnostic) -> Value {
    let mut properties = match diagnostic.blocking() {
        Blocking::BlocksTheCheck => json!({ "code": diagnostic.code().as_str() }),
        Blocking::ReportedWithoutBlocking => json!({
            "code": diagnostic.code().as_str(),
            "blocking": "reported-without-blocking",
        }),
    };
    if let (Some(object), Some(help)) = (properties.as_object_mut(), diagnostic.help()) {
        object.insert("help".to_owned(), Value::String(help.to_owned()));
    }
    properties
}

/// GitHub code scanning stores `message.text` of a result with its line breaks. It drops
/// `message.markdown` and the `properties` of a result, so the help text is the second paragraph
/// of `message.text`.
///
/// - one SARIF file with the help text in four places, uploaded to code scanning of
///   `kjanat/action-ref-lab` at commit `33007b32338c7402ea0fe5877c453ab5de4ef917`
///   ([uploaded file][sarif-help-text-placement]). The alerts API returned the second paragraph of
///   `message.text` and the `help` of a rule, and returned neither `properties.help` nor
///   `message.markdown`.
///
/// [sarif-help-text-placement]: https://github.com/kjanat/actionlint-rs/blob/a4d173dbbea5ed5ac2d1fdc8b0f5f2f6fb4c4bef/crates/actionlint-conformance-testing/probes/github/2026-12-09-sarif-help-text-placement/sarif-help-text-placement.sarif
fn message_text(diagnostic: &Diagnostic) -> String {
    match diagnostic.help() {
        None => diagnostic.message().to_owned(),
        Some(help) => [diagnostic.message(), "", &format!("help: {help}")].join("\n"),
    }
}

fn result(project: &Project, diagnostic: &Diagnostic, rule_index: usize) -> Value {
    let mut result = json!({
        "ruleId": diagnostic.rule().as_str(),
        "ruleIndex": rule_index,
        "level": level(diagnostic.severity()),
        "message": { "text": message_text(diagnostic) },
        "locations": physical_location(project, diagnostic.origin()).into_iter().collect::<Vec<_>>(),
        "properties": properties(diagnostic),
    });
    if let Some(object) = result.as_object_mut() {
        if !diagnostic.reported_through().is_empty() {
            object.insert(
                "relatedLocations".to_owned(),
                Value::Array(
                    diagnostic
                        .reported_through()
                        .iter()
                        .filter_map(|location| physical_location(project, *location))
                        .collect(),
                ),
            );
        }
        let fixes: Vec<Value> = diagnostic
            .fixes()
            .iter()
            .filter_map(|fix| sarif_fix(project, fix))
            .collect();
        if !fixes.is_empty() {
            object.insert("fixes".to_owned(), Value::Array(fixes));
        }
    }
    result
}

/// SARIF 2.1.0 reports a condition of the tool run as a notification with a level.
///
/// - `error` for a failure of the tool:
///   [section 3.58.6, `level` property][sarif-notification-level]
///
/// [sarif-notification-level]: https://docs.oasis-open.org/sarif/sarif/v2.1.0/os/sarif-v2.1.0-os.html#_Toc34317900
fn rule_defect_notification(defect: &RuleDefect) -> Value {
    json!({
        "level": "error",
        "message": { "text": rule_defect_sentence(defect) },
        "properties": { "rules": [rule_of_defect(defect).as_str()] },
    })
}

pub(crate) fn render_sarif_report(
    projects: &[ProjectAnalysis<'_>],
    tool_version: &str,
) -> Result<String, serde_json::Error> {
    let rules: Vec<String> = projects
        .iter()
        .flat_map(|checked| &checked.analysis.diagnostics)
        .map(|diagnostic| diagnostic.rule().to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let results: Vec<Value> = projects
        .iter()
        .flat_map(|checked| {
            let rules = &rules;
            checked.analysis.diagnostics.iter().map(move |diagnostic| {
                let index = rules
                    .iter()
                    .position(|rule| rule.as_str() == diagnostic.rule().as_str())
                    .unwrap_or_default();
                result(checked.project, diagnostic, index)
            })
        })
        .collect();
    let notifications: Vec<Value> = projects
        .iter()
        .flat_map(|checked| {
            let rule_defects = checked
                .analysis
                .rule_defects
                .iter()
                .map(rule_defect_notification);
            let notes = checked
                .analysis
                .completeness
                .notes()
                .into_iter()
                .map(|note| {
                    let (rules, locations) = match note {
                        IncompletenessNote::Reason { locations, .. } => (None, locations),
                        IncompletenessNote::RulesSkipped {
                            rules, locations, ..
                        } => (Some(rules), locations),
                    };
                    let mut notification = json!({
                        "level": "note",
                        "message": { "text": note.to_string() },
                    });
                    if let Some(object) = notification.as_object_mut() {
                        if !locations.is_empty() {
                            object.insert(
                                "locations".to_owned(),
                                locations
                                    .iter()
                                    .filter_map(|location| {
                                        physical_location(checked.project, *location)
                                    })
                                    .collect(),
                            );
                        }
                        if let Some(rules) = rules {
                            object.insert(
                                "properties".to_owned(),
                                json!({
                                    "rules": rules
                                        .iter()
                                        .map(ToString::to_string)
                                        .collect::<Vec<_>>(),
                                }),
                            );
                        }
                    }
                    notification
                });
            rule_defects.chain(notes)
        })
        .collect();
    let report = json!({
        "$schema": SARIF_SCHEMA,
        "version": SARIF_VERSION,
        "runs": [{
            "tool": {
                "driver": {
                    "name": TOOL_NAME,
                    "version": tool_version,
                    "rules": rules.iter().map(|rule| json!({ "id": rule })).collect::<Vec<_>>(),
                }
            },
            "columnKind": COLUMN_KIND,
            "invocations": [{
                "executionSuccessful": true,
                "toolExecutionNotifications": notifications,
            }],
            "results": results,
        }],
    });
    let mut text = serde_json::to_string(&report)?;
    text.push('\n');
    Ok(text)
}
