use std::collections::HashMap;

use actionlint_diagnostic::CloseSpelling;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::SpellingCandidates;
use actionlint_diagnostic::single_close_spelling;
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::rule_interface::GithubReading;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::Subject;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::AliasUseSite;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::ExpressionDelimiters;
use actionlint_yaml_syntax::ScalarStyle;
use actionlint_yaml_syntax::YamlStream;

fn alias_uses_of_document(document: &ProjectDocument) -> &[AliasUseSite] {
    document
        .workflow()
        .map(|workflow| workflow.alias_uses.as_slice())
        .or_else(|| {
            document
                .action_manifest()
                .map(|manifest| manifest.alias_uses.as_slice())
        })
        .unwrap_or_default()
}

/// The source text of `span` in the document of the rule's scope, when an edit there changes only
/// this occurrence.
///
/// A span inside a node that an alias repeats gives `None`: an edit there would change every
/// place that repeats the node.
pub(crate) fn editable_source_text<'project, S: Subject>(
    context: &RuleContext<'project, S>,
    span: Span,
) -> Option<&'project str> {
    let document = context.scope().document;
    let repeated_by_an_alias = alias_uses_of_document(document)
        .iter()
        .any(|site| site.anchored_node.contains_span(span) || span.contains_span(site.alias));
    if repeated_by_an_alias {
        return None;
    }
    document.source().slice(span)
}

/// An edit that replaces a scalar written verbatim, without quotes, escapes or line breaks.
///
/// The edit exists when the source text under `span` is exactly `value`.
pub(crate) fn verbatim_scalar_replacement<S: Subject>(
    context: &RuleContext<'_, S>,
    span: Span,
    value: &str,
    replacement: impl Into<String>,
) -> Option<ProposedEdit> {
    let written = editable_source_text(context, span)?;
    (written == value && !value.is_empty() && !value.contains('\n')).then(|| ProposedEdit {
        span,
        replacement: replacement.into(),
    })
}

/// The replacement is a word that YAML reads as the same plain string.
pub(crate) fn is_plain_yaml_word(replacement: &str) -> bool {
    replacement
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_')
        && replacement.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '/')
        })
        && replacement.parse::<f64>().is_err()
        && !["true", "false", "null"]
            .iter()
            .any(|word| replacement.eq_ignore_ascii_case(word))
}

/// A fix that renames the text under `span` to the one candidate that is a close spelling of it.
///
/// The text under `span` must be `written`, verbatim, and the candidate a plain word, so the
/// replacement reads as the candidate wherever the text stands.
pub(crate) fn close_spelling_rename<'candidate, S: Subject>(
    context: &RuleContext<'_, S>,
    span: Span,
    written: &str,
    candidates: impl IntoIterator<Item = &'candidate str>,
) -> Option<ProposedFix> {
    rename_to_close_spelling(
        context,
        span,
        written,
        single_close_spelling(written, candidates)?,
    )
}

/// [`close_spelling_rename`] to a candidate that the caller found.
pub(crate) fn rename_to_close_spelling<S: Subject>(
    context: &RuleContext<'_, S>,
    span: Span,
    written: &str,
    close: CloseSpelling<'_>,
) -> Option<ProposedFix> {
    if !is_plain_yaml_word(close.candidate) {
        return None;
    }
    let edit = verbatim_scalar_replacement(context, span, written, close.candidate)?;
    Some(ProposedFix {
        title: format!("Rename \"{written}\" to \"{}\"", close.candidate),
        applicability: close.difference.rename_applicability(),
        edits: vec![edit],
    })
}

/// The wording for a name that is a misspelling of `intended`.
pub(crate) fn misspelled_name_wording(written: &str, intended: &str) -> DiagnosticWording {
    DiagnosticWording::stating(format!("\"{written}\" should be \"{intended}\""))
}

/// The unknown keys of one mapping, with the known keys that the mapping lacks.
pub(crate) struct UnknownKeysOfOneMapping<'keys> {
    absent_known_keys: SpellingCandidates<&'keys str>,
    /// How many of the unknown keys are a close spelling of each absent known key.
    close_spelling_counts: HashMap<String, usize>,
    /// Whether `working-dir` stands for the known key `working-directory`.
    known_keys_can_be_shortened: bool,
}

impl<'keys> UnknownKeysOfOneMapping<'keys> {
    pub(crate) fn new(
        unknown_keys: impl IntoIterator<Item = &'keys str>,
        absent_known_keys: impl IntoIterator<Item = &'keys str>,
    ) -> Self {
        let absent_known_keys = SpellingCandidates::new(absent_known_keys);
        let mut close_spelling_counts = HashMap::new();
        for unknown_key in unknown_keys {
            if let Some(close) = absent_known_keys.single_close_spelling(unknown_key) {
                *close_spelling_counts
                    .entry(close.candidate.to_owned())
                    .or_default() += 1;
            }
        }
        Self {
            absent_known_keys,
            close_spelling_counts,
            known_keys_can_be_shortened: false,
        }
    }

    pub(crate) fn with_known_keys_that_can_be_shortened(self) -> Self {
        Self {
            known_keys_can_be_shortened: true,
            ..self
        }
    }

    fn close(&self, written: &str) -> Option<CloseSpelling<'_>> {
        self.absent_known_keys
            .single_close_spelling(written)
            .or_else(|| {
                self.absent_known_keys
                    .single_name_shortened_to(written)
                    .filter(|_| self.known_keys_can_be_shortened)
            })
    }

    /// The known key that `written`, one of the unknown keys, is close to.
    pub(crate) fn close_spelling(&self, written: &str) -> Option<&str> {
        self.close(written).map(|close| close.candidate)
    }

    /// Whether another unknown key is close to the known key that one of them is close to.
    fn another_key_is_close_to(&self, known_key: &str) -> bool {
        self.close_spelling_counts
            .get(known_key)
            .is_some_and(|count| *count > 1)
    }

    /// A fix that renames `written`, one of the unknown keys, to the known key it is close to.
    ///
    /// The fix needs review when another unknown key is close to the same known key.
    pub(crate) fn close_spelling_rename<S: Subject>(
        &self,
        context: &RuleContext<'_, S>,
        span: Span,
        written: &str,
    ) -> Option<ProposedFix> {
        let close = self.close(written)?;
        let mut fix = rename_to_close_spelling(context, span, written, close)?;
        if self.another_key_is_close_to(close.candidate) {
            fix.applicability = FixApplicability::NeedsReview;
        }
        Some(fix)
    }
}

/// The wording for a value that no candidate matches, naming the candidate it misspells.
pub(crate) fn misspelled_or_else<'candidate>(
    written: &str,
    candidates: impl IntoIterator<Item = &'candidate str>,
    without_a_close_spelling: impl FnOnce() -> DiagnosticWording,
) -> DiagnosticWording {
    single_close_spelling(written, candidates).map_or_else(without_a_close_spelling, |close| {
        misspelled_name_wording(written, close.candidate)
    })
}

/// The help tells what to do by hand, so a fix that does it takes its place.
pub(crate) fn help_without_a_fix(
    statement: DiagnosticWording,
    help: impl Into<String>,
    fix: Option<&ProposedFix>,
) -> DiagnosticWording {
    match fix {
        Some(_) => statement,
        None => statement.with_help(help.into()),
    }
}

/// YAML reads quotes, brackets and spaces inside `${{ }}` as written in a plain scalar outside a
/// flow collection, in a double-quoted scalar and in a block scalar.
pub(crate) fn single_quotes_fit_the_scalar_around(yaml_stream: &YamlStream, span: Span) -> bool {
    let Some(found) = yaml_stream.node_at_span(span) else {
        return false;
    };
    let Some(scalar) = found.node.as_scalar() else {
        return false;
    };
    match scalar.style {
        ScalarStyle::Plain => !found.is_inside_a_flow_collection(),
        ScalarStyle::DoubleQuoted | ScalarStyle::Literal(_) | ScalarStyle::Folded(_) => true,
        ScalarStyle::SingleQuoted => false,
    }
}

/// The comment lines directly above a key belong to it, so the permissions stand above them.
fn without_the_comment_lines_at_the_end<'text>(lines: &'text str, indentation: &str) -> &'text str {
    let mut remaining = lines;
    while let Some(earlier) = remaining.strip_suffix('\n') {
        let start_of_the_last_line = earlier.rfind('\n').map_or(0, |line_break| line_break + 1);
        let is_a_comment_of_the_key = earlier[start_of_the_last_line..]
            .strip_prefix(indentation)
            .is_some_and(|text| text.starts_with('#'));
        if !is_a_comment_of_the_key {
            break;
        }
        remaining = &remaining[..start_of_the_last_line];
    }
    remaining
}

/// The key has to be the first text of its line, behind spaces only.
pub(crate) fn lines_before_the_key<S: Subject>(
    context: &RuleContext<'_, S>,
    key: Span,
    lines: &[String],
) -> Option<ProposedEdit> {
    editable_source_text(context, key)?;
    let before_the_key = context
        .scope()
        .document
        .source()
        .slice(Span::new(ByteOffset::new(0), key.start())?)?;
    let indentation = before_the_key
        .rsplit_once('\n')
        .map_or(before_the_key, |(_, line)| line);
    if !indentation.bytes().all(|byte| byte == b' ') {
        return None;
    }
    let earlier_lines = without_the_comment_lines_at_the_end(
        &before_the_key[..before_the_key.len() - indentation.len()],
        indentation,
    );
    let place = ByteOffset::from_usize(earlier_lines.len() + indentation.len())?;
    let line_end = if earlier_lines.ends_with("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut replacement = lines.join(&format!("{line_end}{indentation}"));
    replacement.push_str(line_end);
    let follows_a_blank_line = earlier_lines
        .strip_suffix(line_end)
        .is_some_and(|text| text.ends_with('\n'));
    if follows_a_blank_line {
        replacement.push_str(line_end);
    }
    replacement.push_str(indentation);
    Some(ProposedEdit {
        span: Span::empty_at(place),
        replacement,
    })
}

pub(crate) fn report_with_fix_when_available(
    report: &mut Reporter,
    code: &'static RuleCode,
    span: Span,
    wording: impl Into<DiagnosticWording>,
    fix: Option<ProposedFix>,
) {
    match fix {
        Some(fix) => report.report_with_fix(code, span, wording, fix),
        None => report.report(code, span, wording),
    }
}

pub(crate) fn report_github_reading_with_fix_when_available(
    report: &mut Reporter,
    code: &'static RuleCode,
    span: Span,
    reading: GithubReading,
    wording: impl Into<DiagnosticWording>,
    fix: Option<ProposedFix>,
) {
    match fix {
        Some(fix) => report.report_github_reading_with_fix(code, span, reading, wording, fix),
        None => report.report_github_reading(code, span, reading, wording),
    }
}

/// A fix that turns `${{ x }}` into `${{ function(x) }}`, when the source holds the expression text
/// verbatim.
pub(crate) fn expression_wrapped_in_function_fix<S: Subject>(
    context: &RuleContext<'_, S>,
    expression: &EmbeddedExpression,
    function: &str,
) -> Option<ProposedFix> {
    if expression.delimiters != ExpressionDelimiters::DollarDoubleBraces
        || editable_source_text(context, expression.inner_span)? != expression.text
    {
        return None;
    }
    let inner = expression.text.trim();
    Some(ProposedFix {
        title: format!("Write \"${{{{ {function}({inner}) }}}}\""),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span: expression.inner_span,
            replacement: format!(" {function}({inner}) "),
        }],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unknown_keys_of_a_mapping_are_read_once_for_all_their_findings() {
        let unknown: Vec<String> = (0..100).map(|number| format!("tiken-{number}")).collect();
        let known: Vec<String> = (0..100).map(|number| format!("token-{number}")).collect();
        let mut read_count = 0;
        let keys = UnknownKeysOfOneMapping::new(
            unknown
                .iter()
                .map(String::as_str)
                .chain(["tokn-7"])
                .inspect(|_| read_count += 1),
            known.iter().map(String::as_str),
        );
        let close_to_two: Vec<&String> = known
            .iter()
            .filter(|key| keys.another_key_is_close_to(key))
            .collect();
        similar_asserts::assert_eq!(actual: close_to_two, expected: ["token-7"]);
        similar_asserts::assert_eq!(actual: read_count, expected: 101);
    }
}
