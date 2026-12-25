use actionlint_diagnostic::{DiagnosticWording, FixApplicability, single_close_spelling};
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
    let close = single_close_spelling(written, candidates)?;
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

pub(crate) fn close_spelling_rename_of_unknown_key<S: Subject>(
    context: &RuleContext<'_, S>,
    span: Span,
    written: &str,
    unknown_keys_of_the_mapping: &[&str],
    candidates: &[&str],
) -> Option<ProposedFix> {
    let mut fix = close_spelling_rename(context, span, written, candidates.iter().copied())?;
    let destination = single_close_spelling(written, candidates.iter().copied())?.candidate;
    let mut other_unknown_keys = unknown_keys_of_the_mapping.to_vec();
    if let Some(own) = other_unknown_keys.iter().position(|key| *key == written) {
        other_unknown_keys.remove(own);
    }
    let another_key_takes_the_destination = other_unknown_keys.iter().any(|other| {
        single_close_spelling(other, candidates.iter().copied())
            .is_some_and(|close| close.candidate == destination)
    });
    if another_key_takes_the_destination {
        fix.applicability = FixApplicability::NeedsReview;
    }
    Some(fix)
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
