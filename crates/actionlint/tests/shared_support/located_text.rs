use actionlint::CheckedProject;
use actionlint_diagnostics::IncompletenessNote;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_semantic::Project;

pub type LinePrefixAndSpanText<'project> = (&'project str, &'project str);

pub fn line_prefix_and_span_text(
    project: &Project,
    location: Location,
) -> LinePrefixAndSpanText<'_> {
    let source = project.source(location.source).unwrap();
    let text_before_the_span = &source.text()[..location.span.start().to_usize()];
    let line_start = text_before_the_span
        .rfind('\n')
        .map_or(0, |line_break| line_break + 1);
    (
        text_before_the_span[line_start..].trim_start(),
        source.slice(location.span).unwrap(),
    )
}

pub type RulesAndLocatedTextsOfAnIncompletenessNote<'checked> = (
    Vec<&'checked str>,
    Option<&'checked str>,
    Vec<LinePrefixAndSpanText<'checked>>,
);

pub fn rules_and_located_texts_of_each_incompleteness_note(
    checked: &CheckedProject,
) -> Vec<RulesAndLocatedTextsOfAnIncompletenessNote<'_>> {
    checked
        .analysis
        .completeness
        .notes()
        .into_iter()
        .map(|note| {
            let (rules, skipped, locations): (&[RuleId], _, &[Location]) = match note {
                IncompletenessNote::Reason { locations, .. } => (&[], None, locations),
                IncompletenessNote::Unevaluated {
                    rules,
                    reason,
                    locations,
                } => (rules, Some(reason.document), locations),
            };
            (
                rules.iter().map(RuleId::as_str).collect(),
                skipped,
                locations
                    .iter()
                    .map(|location| line_prefix_and_span_text(&checked.project, *location))
                    .collect(),
            )
        })
        .collect()
}
