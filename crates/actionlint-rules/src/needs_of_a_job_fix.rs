use actionlint_analysis::rule_interface::ProposedEdit;
use actionlint_analysis::rule_interface::ProposedFix;
use actionlint_analysis::rule_interface::RuleContext;
use actionlint_analysis::rule_interface::Subject;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::ProjectDocument;
use actionlint_workflow_documents::model::Job;
use actionlint_yaml_syntax::CollectionStyle;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::ScalarStyle;

use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::is_plain_yaml_word;
use crate::source_text_edits::lines_before_the_key;

/// A fix that adds `needed` to the `needs` of `job`, unless `needed` waits for `job` itself.
pub(crate) fn needs_addition_fix<S: Subject>(
    context: &RuleContext<'_, S>,
    document: &ProjectDocument,
    job: &Job,
    needed: &Job,
) -> Option<ProposedFix> {
    if document.is_or_needs_the_job(needed, job) {
        return None;
    }
    let id = needed.id.value.as_str();
    let written_id = if is_plain_yaml_word(id) {
        id.to_owned()
    } else {
        format!("\"{id}\"")
    };
    let yaml_stream = &context.scope().document.layout().yaml_stream;
    let edit = match &job.needs {
        None => {
            let mapping = yaml_stream.node_at_span(job.span)?.node.as_mapping()?;
            if mapping.style != CollectionStyle::Block {
                return None;
            }
            lines_before_the_key(
                context,
                mapping.entries.first()?.key.span,
                &[format!("needs: {written_id}")],
            )?
        }
        Some(needs) => {
            let written = editable_source_text(context, needs.span)?;
            match &yaml_stream.node_at_span(needs.span)?.node.kind {
                NodeKind::Scalar(scalar) if scalar.style == ScalarStyle::Plain => ProposedEdit {
                    span: needs.span,
                    replacement: format!("[{written}, {written_id}]"),
                },
                NodeKind::Sequence(sequence) => {
                    let last = sequence.items.last()?.span;
                    match sequence.style {
                        CollectionStyle::Flow => ProposedEdit {
                            span: Span::empty_at(last.end()),
                            replacement: format!(", {written_id}"),
                        },
                        CollectionStyle::Block => {
                            item_after_the_line_of(context, last, &written_id)?
                        }
                    }
                }
                NodeKind::Scalar(_)
                | NodeKind::Mapping(_)
                | NodeKind::Alias(_)
                | NodeKind::Omitted(_) => return None,
            }
        }
    };
    Some(ProposedFix {
        title: format!("Add \"{id}\" to needs"),
        applicability: FixApplicability::NeedsReview,
        edits: vec![edit],
    })
}

/// The new item stands on its own line, after a comment that ends the line of the last item.
fn item_after_the_line_of<S: Subject>(
    context: &RuleContext<'_, S>,
    item: Span,
    added: &str,
) -> Option<ProposedEdit> {
    let text = context.scope().document.source().text();
    let before = text.get(..item.start().to_usize())?;
    let after = text.get(item.end().to_usize()..)?;
    let line = before.rsplit_once('\n').map_or(before, |(_, line)| line);
    let indentation = line.strip_suffix("- ")?;
    if !indentation.bytes().all(|byte| byte == b' ') {
        return None;
    }
    let line_length = after.find('\n').unwrap_or(after.len());
    let rest_of_the_line = after.get(..line_length)?;
    let (rest_of_the_line, line_end) = match rest_of_the_line.strip_suffix('\r') {
        Some(rest) => (rest, "\r\n"),
        None => (rest_of_the_line, "\n"),
    };
    let place = ByteOffset::from_usize(item.end().to_usize() + rest_of_the_line.len())?;
    Some(ProposedEdit {
        span: Span::empty_at(place),
        replacement: format!("{line_end}{indentation}- {added}"),
    })
}
