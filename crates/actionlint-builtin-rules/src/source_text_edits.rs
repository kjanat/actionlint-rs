use std::cell::OnceCell;
use std::collections::HashMap;

use actionlint_diagnostic::{
    CloseSpelling, DiagnosticWording, FixApplicability, SpellingCandidates, single_close_spelling,
};
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::rule_interface::{
    GithubReading, ProposedEdit, ProposedFix, Reporter, RuleCode, RuleContext, Subject,
};
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::{
    AliasUseSite, EmbeddedExpression, ExpressionDelimiters,
};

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

/// The unknown keys of one mapping, with the known keys that the mapping lacks.
pub(crate) struct UnknownKeysOfOneMapping<'keys> {
    unknown_keys: Vec<&'keys str>,
    absent_known_keys: SpellingCandidates<&'keys str>,
    /// How many of the unknown keys are a close spelling of each absent known key.
    close_spelling_counts: OnceCell<HashMap<String, usize>>,
}

impl<'keys> UnknownKeysOfOneMapping<'keys> {
    pub(crate) fn new(
        unknown_keys: impl IntoIterator<Item = &'keys str>,
        absent_known_keys: impl IntoIterator<Item = &'keys str>,
    ) -> Self {
        Self {
            unknown_keys: unknown_keys.into_iter().collect(),
            absent_known_keys: SpellingCandidates::new(absent_known_keys),
            close_spelling_counts: OnceCell::new(),
        }
    }

    fn count_of_close_spellings(&self, known_key: &str) -> usize {
        self.close_spelling_counts
            .get_or_init(|| {
                let mut counts = HashMap::new();
                for unknown_key in &self.unknown_keys {
                    if let Some(close) = self.absent_known_keys.single_close_spelling(unknown_key) {
                        *counts.entry(close.candidate.to_owned()).or_default() += 1;
                    }
                }
                counts
            })
            .get(known_key)
            .copied()
            .unwrap_or_default()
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
        let close = self.absent_known_keys.single_close_spelling(written)?;
        let mut fix = rename_to_close_spelling(context, span, written, close)?;
        if self.count_of_close_spellings(close.candidate) > 1 {
            fix.applicability = FixApplicability::NeedsReview;
        }
        Some(fix)
    }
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
