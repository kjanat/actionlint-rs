use std::ops::Range;

use actionlint_plugin_sdk::types::ScriptTemplate;

use crate::rshellcheck_run::Finding;
use crate::rshellcheck_run::RshellcheckRunResult;
use crate::rshellcheck_run::RshellcheckRunSettings;
use crate::rshellcheck_run::ScriptReplacement;
use crate::rshellcheck_run::run_rshellcheck;
use crate::shell_script_parsing::ShellScriptFailsToParse;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TemplateAssignment {
    pub template: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReportedWhen {
    Always,
    SomeVariants {
        alternatives: Vec<Vec<TemplateAssignment>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TemplatedFinding {
    pub finding: Finding,
    pub reported_when: ReportedWhen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RshellcheckRunResultOverTemplateVariants {
    pub findings: Vec<TemplatedFinding>,
    pub dataflow_stop: Option<&'static str>,
    pub parse_failure: Option<ShellScriptFailsToParse>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TemplateValues {
    Masked,
    Enumerated(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Template {
    byte_range: Range<usize>,
    values: TemplateValues,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Substitution {
    template_index: usize,
    variant_range: Range<usize>,
    value: String,
    alternatives: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Variant {
    text: String,
    substitutions: Vec<Substitution>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OffsetBound {
    Start,
    End,
}

/// The variants follow `Variants` and `mergeVariants` in the Go implementation.
///
/// - `Variants`: [`mask/variants.go`, line 21][variants]
/// - `mergeVariants`: [`backends/variants.go`, line 21][merge-variants]
///
/// [variants]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/externallinters/preparation/mask/variants.go#L21
/// [merge-variants]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/scriptanalysis/backends/variants.go#L21
pub(crate) fn run_rshellcheck_over_template_variants(
    text: &str,
    script_templates: &[ScriptTemplate],
    run: &RshellcheckRunSettings<'_>,
) -> RshellcheckRunResultOverTemplateVariants {
    let templates = templates_of(text, script_templates);
    let variant_count = templates
        .iter()
        .filter_map(|template| match &template.values {
            TemplateValues::Enumerated(values) => Some(values.len()),
            TemplateValues::Masked => None,
        })
        .max()
        .unwrap_or(1);
    let variants: Vec<Variant> = (0..variant_count)
        .map(|index| variant_of(text, &templates, index))
        .collect();
    let mut merged: Vec<(Finding, Vec<usize>)> = Vec::new();
    let mut dataflow_stop = None;
    let mut parse_failures = Vec::new();
    for (index, variant) in variants.iter().enumerate() {
        let RshellcheckRunResult {
            findings,
            dataflow_stop: stop,
            parse_failure: failure,
        } = run_rshellcheck(&variant.text, run);
        dataflow_stop = dataflow_stop.or(stop);
        parse_failures.extend(failure);
        for mut finding in findings {
            finding.byte_range =
                original_range(&finding.byte_range, &variant.substitutions, &templates);
            finding.fix = finding.fix.and_then(|replacements| {
                original_replacements(replacements, &variant.substitutions, &templates)
            });
            match merged
                .iter_mut()
                .find(|(known, _)| known.is_the_same_finding_as(&finding))
            {
                Some((known, reporting)) => {
                    if known.fix != finding.fix {
                        known.fix = None;
                    }
                    if reporting.last() != Some(&index) {
                        reporting.push(index);
                    }
                }
                None => merged.push((finding, vec![index])),
            }
        }
    }
    let findings = merged
        .into_iter()
        .map(|(finding, reporting)| {
            let reported_when = if reporting.len() == variants.len() {
                ReportedWhen::Always
            } else {
                ReportedWhen::SomeVariants {
                    alternatives: conditions_of(
                        text,
                        &templates,
                        &variants,
                        &reporting,
                        &finding.byte_range,
                    ),
                }
            };
            TemplatedFinding {
                finding,
                reported_when,
            }
        })
        .collect();
    RshellcheckRunResultOverTemplateVariants {
        findings,
        dataflow_stop,
        parse_failure: if parse_failures.len() == variants.len() {
            parse_failures.into_iter().next()
        } else {
            None
        },
    }
}

fn templates_of(text: &str, script_templates: &[ScriptTemplate]) -> Vec<Template> {
    script_templates
        .iter()
        .filter_map(|template| {
            let byte_range = usize::try_from(template.text.start).ok()?
                ..usize::try_from(template.text.end).ok()?;
            let values = template
                .alternatives
                .clone()
                .filter(|_| !spans_rows(text, &byte_range))
                .filter(|values| !values.iter().any(|value| spans_rows_in(value)))
                .map_or(TemplateValues::Masked, TemplateValues::Enumerated);
            Some(Template { byte_range, values })
        })
        .collect()
}

fn spans_rows(text: &str, range: &Range<usize>) -> bool {
    text.get(range.clone()).is_some_and(spans_rows_in)
}

fn spans_rows_in(text: &str) -> bool {
    text.contains(['\n', '\r'])
}

fn variant_of(text: &str, templates: &[Template], index: usize) -> Variant {
    let mut variant_text = String::with_capacity(text.len());
    let mut substitutions = Vec::new();
    let mut copied_until = 0;
    for (template_index, template) in templates.iter().enumerate() {
        variant_text.push_str(
            text.get(copied_until..template.byte_range.start)
                .unwrap_or_default(),
        );
        copied_until = template.byte_range.end;
        match &template.values {
            TemplateValues::Enumerated(values) => {
                let value = values
                    .get(index % values.len().max(1))
                    .cloned()
                    .unwrap_or_default();
                let start = variant_text.len();
                variant_text.push_str(&value);
                substitutions.push(Substitution {
                    template_index,
                    variant_range: start..variant_text.len(),
                    value,
                    alternatives: values.len(),
                });
            }
            TemplateValues::Masked => {
                let masked = text.get(template.byte_range.clone()).unwrap_or_default();
                variant_text.extend(masked.chars().flat_map(|character| match character {
                    '\n' | '\r' => vec![character],
                    other => vec!['_'; other.len_utf8()],
                }));
            }
        }
    }
    variant_text.push_str(text.get(copied_until..).unwrap_or_default());
    Variant {
        text: variant_text,
        substitutions,
    }
}

fn touches_the_inside_of(range: &Range<usize>, other: &Range<usize>) -> bool {
    if range.is_empty() {
        other.start < range.start && range.start < other.end
    } else {
        range.start < other.end && other.start < range.end
    }
}

fn original_replacements(
    replacements: Vec<ScriptReplacement>,
    substitutions: &[Substitution],
    templates: &[Template],
) -> Option<Vec<ScriptReplacement>> {
    replacements
        .into_iter()
        .map(|replacement| {
            let crosses_a_substituted_value = substitutions.iter().any(|substitution| {
                touches_the_inside_of(&replacement.byte_range, &substitution.variant_range)
            });
            if crosses_a_substituted_value {
                return None;
            }
            let byte_range = original_range(&replacement.byte_range, substitutions, templates);
            let crosses_a_template = templates
                .iter()
                .any(|template| touches_the_inside_of(&byte_range, &template.byte_range));
            (!crosses_a_template).then_some(ScriptReplacement {
                byte_range,
                text: replacement.text,
            })
        })
        .collect()
}

fn original_range(
    range: &Range<usize>,
    substitutions: &[Substitution],
    templates: &[Template],
) -> Range<usize> {
    let start = original_offset(range.start, OffsetBound::Start, substitutions, templates);
    let end = original_offset(range.end, OffsetBound::End, substitutions, templates);
    start..end.max(start)
}

fn original_offset(
    offset: usize,
    bound: OffsetBound,
    substitutions: &[Substitution],
    templates: &[Template],
) -> usize {
    let mut original_end = 0;
    let mut variant_end = 0;
    for substitution in substitutions {
        let Some(template) = templates.get(substitution.template_index) else {
            continue;
        };
        let value_start = substitution.variant_range.start;
        if offset < value_start || (bound == OffsetBound::End && offset == value_start) {
            break;
        }
        if offset < substitution.variant_range.end {
            return match bound {
                OffsetBound::Start => template.byte_range.start,
                OffsetBound::End => template.byte_range.end,
            };
        }
        original_end = template.byte_range.end;
        variant_end = substitution.variant_range.end;
    }
    original_end + offset.saturating_sub(variant_end)
}

fn row_of(text: &str, offset: usize) -> usize {
    text.as_bytes()
        .iter()
        .take(offset)
        .filter(|byte| **byte == b'\n')
        .count()
        + 1
}

fn conditions_of(
    text: &str,
    templates: &[Template],
    variants: &[Variant],
    reporting: &[usize],
    finding_range: &Range<usize>,
) -> Vec<Vec<TemplateAssignment>> {
    let first_row = row_of(text, finding_range.start);
    let last_row = row_of(text, finding_range.end).max(first_row);
    let near_finding = |substitution: &Substitution| {
        templates
            .get(substitution.template_index)
            .map(|template| row_of(text, template.byte_range.start))
            .is_some_and(|row| (first_row..=last_row).contains(&row))
    };
    let varies = |substitution: &&Substitution| substitution.alternatives > 1;
    let near = reporting
        .first()
        .and_then(|index| variants.get(*index))
        .is_some_and(|variant| {
            variant
                .substitutions
                .iter()
                .filter(varies)
                .any(near_finding)
        });
    let mut conditions: Vec<Vec<TemplateAssignment>> = Vec::new();
    for variant in reporting.iter().filter_map(|index| variants.get(*index)) {
        let condition: Vec<TemplateAssignment> = variant
            .substitutions
            .iter()
            .filter(varies)
            .filter(|substitution| !near || near_finding(substitution))
            .filter_map(|substitution| {
                let template = templates.get(substitution.template_index)?;
                Some(TemplateAssignment {
                    template: text.get(template.byte_range.clone())?.to_owned(),
                    value: substitution.value.clone(),
                })
            })
            .collect();
        if !condition.is_empty() && !conditions.contains(&condition) {
            conditions.push(condition);
        }
    }
    conditions
}

#[cfg(test)]
mod tests {
    use actionlint_plugin_sdk::types::TextRange;
    use indoc::formatdoc;
    use indoc::indoc;
    use rshellcheck_core::Severity;
    use rshellcheck_core::Shell;

    use super::*;

    fn template(text: &str, template: &str, alternatives: Option<&[&str]>) -> ScriptTemplate {
        let start = text.find(template).unwrap();
        ScriptTemplate {
            text: TextRange {
                start: u32::try_from(start).unwrap(),
                end: u32::try_from(start + template.len()).unwrap(),
            },
            alternatives: alternatives
                .map(|values| values.iter().map(|value| (*value).to_owned()).collect()),
        }
    }

    fn summary<'text>(
        text: &'text str,
        templates: &[ScriptTemplate],
    ) -> Vec<(i64, &'text str, ReportedWhen)> {
        run_rshellcheck_over_template_variants(
            text,
            templates,
            &RshellcheckRunSettings {
                dialect: Shell::Bash,
                startup_line: None,
                excluded_codes: &[],
                minimum_severity: Severity::StyleC,
            },
        )
        .findings
        .into_iter()
        .map(|finding| {
            (
                finding.finding.code,
                &text[finding.finding.byte_range],
                finding.reported_when,
            )
        })
        .collect()
    }

    fn when(assignments: &[(&str, &str)]) -> Vec<TemplateAssignment> {
        assignments
            .iter()
            .map(|(template, value)| TemplateAssignment {
                template: (*template).to_owned(),
                value: (*value).to_owned(),
            })
            .collect()
    }

    #[test]
    fn templates_without_alternatives_are_masked_and_findings_always_apply() {
        let text = "echo ${{ github.sha }} $1\n";
        similar_asserts::assert_eq!(
            actual: summary(text, &[template(text, "${{ github.sha }}", None)]),
            expected: [(2086, "$1", ReportedWhen::Always)]
        );
    }

    #[test]
    fn a_finding_that_only_one_value_causes_names_that_value_and_later_offsets_hold() {
        let home = "${{ github.event_name == 'push' && '$HOME' || 'x' }}";
        let exclude = "${{ github.ref != 'main' && '*.txt' || '' }}";
        let text = formatdoc!(
            r#"
            cat {exclude} x
            echo {home} $1
        "#
        );
        similar_asserts::assert_eq!(
            actual: summary(
                &text,
                &[
                    template(&text, exclude, Some(&["*.txt", ""])),
                    template(&text, home, Some(&["$HOME", "x"])),
                ]
            ),
            expected: [
                (
                    2035,
                    exclude,
                    ReportedWhen::SomeVariants {
                        alternatives: vec![when(&[(exclude, "*.txt")])]
                    }
                ),
                (
                    2086,
                    home,
                    ReportedWhen::SomeVariants {
                        alternatives: vec![when(&[(home, "$HOME")])]
                    }
                ),
                (2086, "$1", ReportedWhen::Always),
            ]
        );
    }

    #[test]
    fn templates_spanning_rows_or_yielding_rows_stay_masked() {
        let spanning = indoc! {r#"
            echo ${{
            'a' }} $1
        "#};
        let yielding = "echo ${{ inputs.a && 'x' || 'z' }} $1\n";
        similar_asserts::assert_eq!(
            actual: [
                summary(
                    spanning,
                    &[template(spanning, "${{\n'a' }}", Some(&["a"]))]
                ),
                summary(
                    yielding,
                    &[template(
                        yielding,
                        "${{ inputs.a && 'x' || 'z' }}",
                        Some(&["x\ny", "z"])
                    )]
                ),
            ],
            expected: [
                vec![(2086, "$1", ReportedWhen::Always)],
                vec![(2086, "$1", ReportedWhen::Always)],
            ]
        );
    }

    #[test]
    fn several_alternatives_cycle_with_the_longest_set() {
        let first = "${{ inputs.a && '$A' || 'a' }}";
        let second = "${{ case(inputs.b == 'x', '$B', inputs.b == 'y', 'b', '$C') }}";
        let text = format!("echo {first} {second}\n");
        let reported = ReportedWhen::SomeVariants {
            alternatives: vec![
                when(&[(first, "$A"), (second, "$B")]),
                when(&[(first, "$A"), (second, "$C")]),
            ],
        };
        let findings: Vec<_> = summary(
            &text,
            &[
                template(&text, first, Some(&["$A", "a"])),
                template(&text, second, Some(&["$B", "b", "$C"])),
            ],
        )
        .into_iter()
        .filter(|(code, _, _)| *code == 2086)
        .collect();
        similar_asserts::assert_eq!(
            actual: findings,
            expected: [(2086, first, reported.clone()), (2086, second, reported)]
        );
    }

    #[test]
    fn only_the_templates_near_a_finding_name_its_condition() {
        let far = "${{ inputs.far && 'x' || 'y' }}";
        let near = "${{ inputs.near && '$N' || 'n' }}";
        let text = formatdoc!(
            r#"
            echo {far}


            echo {near}
        "#
        );
        similar_asserts::assert_eq!(
            actual: summary(
                &text,
                &[
                    template(&text, far, Some(&["x", "y"])),
                    template(&text, near, Some(&["$N", "n"])),
                ]
            ),
            expected: [(
                2086,
                near,
                ReportedWhen::SomeVariants {
                    alternatives: vec![when(&[(near, "$N")])]
                }
            )]
        );
    }

    #[test]
    fn offsets_map_through_substitutions_by_bound() {
        let templates = vec![Template {
            byte_range: 2..10,
            values: TemplateValues::Enumerated(vec!["xyz".to_owned()]),
        }];
        let substitutions = vec![Substitution {
            template_index: 0,
            variant_range: 2..5,
            value: "xyz".to_owned(),
            alternatives: 1,
        }];
        let map = |range: Range<usize>| original_range(&range, &substitutions, &templates);
        similar_asserts::assert_eq!(actual: map(0..2), expected: 0..2);
        similar_asserts::assert_eq!(actual: map(1..4), expected: 1..10);
        similar_asserts::assert_eq!(actual: map(2..3), expected: 2..10);
        similar_asserts::assert_eq!(actual: map(3..5), expected: 2..10);
        similar_asserts::assert_eq!(actual: map(5..7), expected: 10..12);
        similar_asserts::assert_eq!(actual: map(4..4), expected: 2..10);
    }

    #[test]
    fn a_fix_that_reaches_into_a_template_is_dropped_and_a_fix_beside_it_maps_past_it() {
        let templates = vec![
            Template {
                byte_range: 2..10,
                values: TemplateValues::Enumerated(vec!["xyz".to_owned()]),
            },
            Template {
                byte_range: 14..20,
                values: TemplateValues::Masked,
            },
        ];
        let substitutions = vec![Substitution {
            template_index: 0,
            variant_range: 2..5,
            value: "xyz".to_owned(),
            alternatives: 1,
        }];
        let map = |byte_range: Range<usize>| {
            original_replacements(
                vec![ScriptReplacement {
                    byte_range,
                    text: "\"".to_owned(),
                }],
                &substitutions,
                &templates,
            )
            .map(|replacements| {
                replacements
                    .into_iter()
                    .map(|replacement| (replacement.byte_range.start, replacement.byte_range.end))
                    .collect::<Vec<_>>()
            })
        };
        similar_asserts::assert_eq!(
            actual: [
                map(2..2),
                map(5..5),
                map(5..6),
                map(1..3),
                map(3..3),
                map(10..10),
                map(8..9),
            ],
            expected: [
                Some(vec![(2, 2)]),
                Some(vec![(10, 10)]),
                Some(vec![(10, 11)]),
                None,
                None,
                None,
                Some(vec![(13, 14)]),
            ]
        );
    }

    #[test]
    fn an_empty_value_maps_following_offsets_past_the_template() {
        let templates = vec![Template {
            byte_range: 1..7,
            values: TemplateValues::Enumerated(vec![String::new()]),
        }];
        let substitutions = vec![Substitution {
            template_index: 0,
            variant_range: 1..1,
            value: String::new(),
            alternatives: 1,
        }];
        similar_asserts::assert_eq!(actual: original_range(&(1..3), &substitutions, &templates), expected: 7..9);
        similar_asserts::assert_eq!(actual: original_range(&(0..1), &substitutions, &templates), expected: 0..1);
    }
}
