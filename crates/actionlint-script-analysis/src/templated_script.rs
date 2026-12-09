use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;

use crate::script_diagnostics::{
    ScriptDiagnosisCompleteness, ScriptDiagnostics, ScriptFinding, ShellScript,
};
use crate::shellcheck::ShellCheck;
use crate::template_values::template_string_alternatives;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateAssignment {
    pub template: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportedWhen {
    Always,
    SomeVariants {
        alternatives: Vec<Vec<TemplateAssignment>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatedFinding {
    pub finding: ScriptFinding,
    pub reported_when: ReportedWhen,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatedDiagnosis {
    pub findings: Vec<TemplatedFinding>,
    pub completeness: ScriptDiagnosisCompleteness,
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

impl ShellCheck {
    /// The variants follow `Variants` and `mergeVariants` in the Go implementation.
    ///
    /// - `Variants`: [`mask/variants.go`, line 21][variants]
    /// - `mergeVariants`: [`backends/variants.go`, line 21][merge-variants]
    ///
    /// [variants]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/externallinters/preparation/mask/variants.go#L21
    /// [merge-variants]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/scriptanalysis/backends/variants.go#L21
    pub fn diagnose_with_templates(&self, script: &ShellScript<'_>) -> TemplatedDiagnosis {
        let templates = templates_of(script.text);
        let variant_count = templates
            .iter()
            .filter_map(|template| match &template.values {
                TemplateValues::Enumerated(values) => Some(values.len()),
                TemplateValues::Masked => None,
            })
            .max()
            .unwrap_or(1);
        let variants: Vec<Variant> = (0..variant_count)
            .map(|index| variant_of(script.text, &templates, index))
            .collect();
        let mut merged: Vec<(ScriptFinding, Vec<usize>)> = Vec::new();
        let mut completeness = ScriptDiagnosisCompleteness::Complete;
        for (index, variant) in variants.iter().enumerate() {
            let diagnosis = self.diagnose(&ShellScript {
                text: &variant.text,
                dialect: script.dialect,
                startup: script.startup,
            });
            completeness = completeness.combined_with(diagnosis.completeness);
            for mut finding in diagnosis.findings {
                finding.byte_range =
                    original_range(&finding.byte_range, &variant.substitutions, &templates);
                match merged.iter_mut().find(|(known, _)| *known == finding) {
                    Some((_, reporting)) => {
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
                            script.text,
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
        TemplatedDiagnosis {
            findings,
            completeness,
        }
    }
}

fn templates_of(text: &str) -> Vec<Template> {
    scan_template_expressions(text)
        .terminated_expressions
        .into_iter()
        .map(|location| {
            let byte_range = location.delimited_span.start().to_usize()
                ..location.delimited_span.end().to_usize();
            let values = text
                .get(location.inner_span.start().to_usize()..location.inner_span.end().to_usize())
                .filter(|_| !spans_rows(text, &byte_range))
                .and_then(template_string_alternatives)
                .filter(|values| !values.iter().any(|value| spans_rows_in(value)))
                .map_or(TemplateValues::Masked, TemplateValues::Enumerated);
            Template { byte_range, values }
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
                    .get(index % values.len())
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
    use super::*;
    use crate::script_diagnostics::{ScriptFindingCode, ShellDialect};
    use crate::shell_startup::ShellStartup;
    use indoc::{formatdoc, indoc};

    fn diagnose(text: &str) -> Vec<TemplatedFinding> {
        ShellCheck::default()
            .diagnose_with_templates(&ShellScript {
                text,
                dialect: ShellDialect::Bash,
                startup: &ShellStartup::default(),
            })
            .findings
    }

    fn summary(findings: &[TemplatedFinding]) -> Vec<(i64, Range<usize>, ReportedWhen)> {
        findings
            .iter()
            .map(|finding| {
                let ScriptFindingCode::ShellCheck(code) = finding.finding.code;
                (
                    code,
                    finding.finding.byte_range.clone(),
                    finding.reported_when.clone(),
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
    fn unknown_templates_are_masked_and_findings_always_apply() {
        let text = "echo ${{ github.sha }} $1\n";
        assert_eq!(
            summary(&diagnose(text)),
            [(2086, 23..25, ReportedWhen::Always)]
        );
    }

    #[test]
    fn a_finding_that_only_one_value_causes_names_that_value() {
        let template = "${{ github.event_name == 'push' && '$HOME' || 'x' }}";
        let text = format!("echo {template} done\n");
        let findings = summary(&diagnose(&text));
        let template_range = 5..5 + template.len();
        assert_eq!(
            findings,
            [
                (
                    2086,
                    template_range.clone(),
                    ReportedWhen::SomeVariants {
                        alternatives: vec![when(&[(template, "$HOME")])]
                    }
                ),
                (
                    1010,
                    template_range.end + 1..template_range.end + 1,
                    ReportedWhen::Always
                ),
            ]
        );
    }

    #[test]
    fn findings_after_a_substituted_template_keep_original_offsets() {
        let exclude = "${{ github.ref != 'main' && '*.txt' || '' }}";
        let home = "${{ github.event_name == 'push' && '$HOME' || 'x' }}";
        let text = formatdoc!(
            r#"
            cat {exclude} x
            echo {home} $1
        "#
        );
        let findings = summary(&diagnose(&text));
        let second_line = "cat ".len() + exclude.len() + " x\n".len();
        let home_start = second_line + "echo ".len();
        let one = home_start + home.len() + 1;
        assert!(
            findings.contains(&(2086, one..one + 2, ReportedWhen::Always)),
            "{findings:?}"
        );
        assert!(
            findings.contains(&(
                2086,
                home_start..home_start + home.len(),
                ReportedWhen::SomeVariants {
                    alternatives: vec![when(&[(home, "$HOME")])]
                }
            )),
            "{findings:?}"
        );
        assert!(
            findings.contains(&(
                2035,
                4..4 + exclude.len(),
                ReportedWhen::SomeVariants {
                    alternatives: vec![when(&[(exclude, "*.txt")])]
                }
            )),
            "{findings:?}"
        );
    }

    #[test]
    fn templates_spanning_rows_or_yielding_rows_stay_masked() {
        let findings = diagnose(indoc! {r#"
            echo ${{
            'a' }} $1
        "#});
        assert_eq!(summary(&findings).len(), 1);
        let findings = diagnose(indoc! {r#"
            echo ${{ inputs.a && 'x
            y' || 'z' }} $1
        "#});
        assert_eq!(summary(&findings).len(), 1);
        assert!(
            findings
                .iter()
                .all(|finding| finding.reported_when == ReportedWhen::Always)
        );
    }

    #[test]
    fn constant_templates_are_substituted_without_a_condition() {
        let text = "echo ${{ '$x' }}\n";
        assert_eq!(
            summary(&diagnose(text)),
            [
                (2154, 5..text.len() - 1, ReportedWhen::Always),
                (2086, 5..text.len() - 1, ReportedWhen::Always),
            ]
        );
    }

    #[test]
    fn several_alternatives_cycle_with_the_longest_set() {
        let first = "${{ inputs.a && '$A' || 'a' }}";
        let second = "${{ case(inputs.b == 'x', '$B', inputs.b == 'y', 'b', '$C') }}";
        let text = format!("echo {first} {second}\n");
        let alternatives = vec![
            when(&[(first, "$A"), (second, "$B")]),
            when(&[(first, "$A"), (second, "$C")]),
        ];
        let reported = ReportedWhen::SomeVariants { alternatives };
        let first_range = 5..5 + first.len();
        let second_range = first_range.end + 1..first_range.end + 1 + second.len();
        let findings: Vec<_> = summary(&diagnose(&text))
            .into_iter()
            .filter(|(code, _, _)| *code == 2086)
            .collect();
        assert_eq!(
            findings,
            [
                (2086, first_range, reported.clone()),
                (2086, second_range, reported)
            ]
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
        let findings = diagnose(&text);
        assert_eq!(findings.len(), 1);
        assert_eq!(
            findings[0].reported_when,
            ReportedWhen::SomeVariants {
                alternatives: vec![when(&[(near, "$N")])]
            }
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
        assert_eq!(map(0..2), 0..2);
        assert_eq!(map(1..4), 1..10);
        assert_eq!(map(2..3), 2..10);
        assert_eq!(map(3..5), 2..10);
        assert_eq!(map(5..7), 10..12);
        assert_eq!(map(4..4), 2..10);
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
        assert_eq!(original_range(&(1..3), &substitutions, &templates), 7..9);
        assert_eq!(original_range(&(0..1), &substitutions, &templates), 0..1);
    }
}
