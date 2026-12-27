use std::collections::HashMap;
use std::collections::HashSet;

use actionlint_analysis::external_rule_providers::UncheckedScript;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::RangeLookup;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;

/// The places of errors, sorted so that a question about one place reads few of them.
#[derive(Debug, Default)]
pub(crate) struct PlacesOfErrors {
    locations: HashSet<Location>,
    spans_by_source: HashMap<SourceId, RangeLookup>,
}

impl PlacesOfErrors {
    pub(crate) fn new(origins: impl IntoIterator<Item = Location>) -> Self {
        let locations: HashSet<Location> = origins.into_iter().collect();
        let mut spans_by_source: HashMap<SourceId, Vec<Span>> = HashMap::new();
        for location in &locations {
            spans_by_source
                .entry(location.source)
                .or_default()
                .push(location.span);
        }
        Self {
            locations,
            spans_by_source: spans_by_source
                .into_iter()
                .map(|(source, spans)| (source, RangeLookup::of_spans(spans)))
                .collect(),
        }
    }

    pub(crate) fn has_one_within(&self, place: Location) -> bool {
        self.spans_by_source
            .get(&place.source)
            .is_some_and(|spans| !spans.inside(place.span).is_empty())
    }

    pub(crate) fn has_one_at_the_shell_of(&self, script: &UncheckedScript) -> bool {
        let has_a_written_shell = script.location != script.step_location;
        if has_a_written_shell {
            self.has_one_within(script.location)
        } else {
            self.locations.contains(&script.location)
        }
    }
}

#[cfg(test)]
mod tests {
    use actionlint_analysis::external_rule_providers::UncheckedScriptReason;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_project_model::step_shells::ScriptLanguage;

    use super::*;

    fn place(source: u32, start: u32, end: u32) -> Location {
        Location {
            source: SourceId::new(source),
            span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
        }
    }

    fn unchecked_script(location: Location, step_location: Location) -> UncheckedScript {
        UncheckedScript {
            reason: UncheckedScriptReason::NoProviderReadsLanguage {
                language: ScriptLanguage::new("pwsh").unwrap(),
            },
            location,
            step_location,
        }
    }

    #[test]
    fn an_error_counts_for_every_place_around_it_in_its_own_source() {
        let errors = PlacesOfErrors::new([place(0, 10, 12), place(1, 30, 40)]);
        similar_asserts::assert_eq!(
            actual: [
                place(0, 10, 12),
                place(0, 5, 20),
                place(0, 11, 20),
                place(1, 10, 12),
                place(1, 0, 50),
                place(2, 0, 50),
            ]
            .map(|location| errors.has_one_within(location)),
            expected: [true, true, false, false, true, false]
        );
    }

    #[test]
    fn a_question_about_one_place_reads_none_of_a_thousand_errors() {
        let mut errors =
            PlacesOfErrors::new((0..1000).map(|number| place(0, 10 * number, 10 * number + 5)));
        errors.locations.clear();
        similar_asserts::assert_eq!(
            actual: [place(0, 0, 9), place(0, 9990, 9999), place(0, 9991, 9999)]
                .map(|location| errors.has_one_within(location)),
            expected: [true, true, false]
        );
    }

    #[test]
    fn an_error_inside_a_step_without_a_written_shell_stands_beside_its_shell() {
        let errors = PlacesOfErrors::new([place(0, 10, 12), place(0, 50, 60)]);
        let step = place(0, 0, 30);
        similar_asserts::assert_eq!(
            actual: [
                unchecked_script(place(0, 9, 13), step),
                unchecked_script(step, step),
                unchecked_script(place(0, 50, 60), place(0, 50, 60)),
            ]
            .map(|script| errors.has_one_at_the_shell_of(&script)),
            expected: [true, false, true]
        );
    }
}
