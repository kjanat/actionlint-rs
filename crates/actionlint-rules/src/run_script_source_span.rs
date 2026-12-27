use std::ops::Range;

use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_workflow_documents::model::RunScriptStep;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TextWithSourceMap;

pub(crate) fn source_span_of_run_script_bytes(
    step: &Step,
    run: &RunScriptStep,
    script: &TextWithSourceMap,
    bytes: Range<usize>,
) -> Span {
    ByteOffset::from_usize(bytes.start)
        .zip(ByteOffset::from_usize(bytes.end))
        .and_then(|(start, end)| Span::new(start, end))
        .and_then(|span| script.source_map.source_span_of(span))
        .unwrap_or_else(|| run.script.as_ref().map_or(step.span, Templated::span))
}
