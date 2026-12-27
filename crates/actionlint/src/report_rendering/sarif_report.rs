use std::collections::BTreeSet;
use std::io;

use actionlint_analysis::rule_defects::RuleDefect;
use actionlint_diagnostics::Blocking;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Fix;
use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::serialized_findings::SerializedLifecycle;
use actionlint_project_model::Project;
use serde::Serialize;
use serde::Serializer;
use serde_json::Value;
use serde_json::json;

use crate::report_rendering::ProjectAnalysis;
use crate::report_rendering::located_text::locate;
use crate::report_rendering::located_text::place_found_inside_with_its_cause;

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
    if let (Some(object), Some(lifecycle)) = (properties.as_object_mut(), diagnostic.lifecycle()) {
        object.insert(
            "lifecycle".to_owned(),
            json!(SerializedLifecycle::from(lifecycle)),
        );
    }
    properties
}

/// GitHub code scanning stores `message.text` of a result with its line breaks. It drops
/// `message.markdown` and the `properties` of a result, so the help text is the second paragraph
/// of `message.text`.
///
/// For a SARIF file with the help text in four places, the alerts API of code scanning returned
/// the second paragraph of `message.text` and the `help` of a rule, and returned neither
/// `properties.help` nor `message.markdown`.
fn message_text(project: &Project, diagnostic: &Diagnostic) -> String {
    let mut lines = vec![diagnostic.message().to_owned()];
    lines.extend(
        place_found_inside_with_its_cause(project, diagnostic)
            .map(|place| format!("found at {place}")),
    );
    if let Some(help) = diagnostic.help() {
        lines.extend([String::new(), format!("help: {help}")]);
    }
    lines.join("\n")
}

fn result(project: &Project, diagnostic: &Diagnostic, rule_index: usize) -> Value {
    let mut result = json!({
        "ruleId": diagnostic.rule().as_str(),
        "ruleIndex": rule_index,
        "level": level(diagnostic.severity()),
        "message": { "text": message_text(project, diagnostic) },
        "locations": physical_location(project, diagnostic.origin()).into_iter().collect::<Vec<_>>(),
        "properties": properties(diagnostic),
    });
    if let Some(object) = result.as_object_mut() {
        if !(diagnostic.found_inside().is_empty() && diagnostic.reported_through().is_empty()) {
            object.insert(
                "relatedLocations".to_owned(),
                Value::Array(
                    diagnostic
                        .found_inside()
                        .iter()
                        .chain(diagnostic.reported_through())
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
        "message": { "text": defect.to_string() },
        "properties": { "rules": [defect.rule().as_str()] },
    })
}

/// The results of a report, each built as a JSON value only while it is written. A finding under a
/// YAML node with many aliases holds one related location for each alias.
struct SarifResults<'report> {
    projects: &'report [ProjectAnalysis<'report>],
    rules: &'report [String],
}

impl Serialize for SarifResults<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.projects.iter().flat_map(|checked| {
            checked.analysis.diagnostics.iter().map(|diagnostic| {
                let index = self
                    .rules
                    .iter()
                    .position(|rule| rule.as_str() == diagnostic.rule().as_str())
                    .unwrap_or_default();
                result(checked.project, diagnostic, index)
            })
        }))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRun<'report> {
    column_kind: &'static str,
    invocations: Value,
    results: SarifResults<'report>,
    tool: Value,
}

#[derive(Serialize)]
struct SarifReport<'report> {
    #[serde(rename = "$schema")]
    schema: &'static str,
    runs: [SarifRun<'report>; 1],
    version: &'static str,
}

pub(crate) fn write_sarif_report(
    projects: &[ProjectAnalysis<'_>],
    tool_version: &str,
    output: &mut dyn io::Write,
) -> io::Result<()> {
    let rules: Vec<String> = projects
        .iter()
        .flat_map(|checked| &checked.analysis.diagnostics)
        .map(|diagnostic| diagnostic.rule().to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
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
                        IncompletenessNote::Unevaluated {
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
    let report = SarifReport {
        schema: SARIF_SCHEMA,
        runs: [SarifRun {
            column_kind: COLUMN_KIND,
            invocations: json!([{
                "executionSuccessful": true,
                "toolExecutionNotifications": notifications,
            }]),
            results: SarifResults {
                projects,
                rules: &rules,
            },
            tool: json!({
                "driver": {
                    "name": TOOL_NAME,
                    "version": tool_version,
                    "rules": rules.iter().map(|rule| json!({ "id": rule })).collect::<Vec<_>>(),
                }
            }),
        }],
        version: SARIF_VERSION,
    };
    serde_json::to_writer(&mut *output, &report)?;
    output.write_all(b"\n")
}
