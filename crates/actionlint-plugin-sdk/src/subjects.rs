use crate::bindings::actionlint::plugin::types::{self, Document, Occurrence, SubjectKind};

pub trait Subject {
    const KIND: SubjectKind;

    type View;

    fn view_of<'call>(
        occurrence: &'call Occurrence,
        document: &'call Document,
    ) -> Option<&'call Self::View>;
}

pub struct DocumentFile;

pub struct Job;

pub struct Step;

pub struct RunScript;

impl Subject for DocumentFile {
    const KIND: SubjectKind = SubjectKind::DocumentFile;

    type View = Document;

    fn view_of<'call>(
        occurrence: &'call Occurrence,
        document: &'call Document,
    ) -> Option<&'call Document> {
        match occurrence {
            Occurrence::DocumentFile => Some(document),
            Occurrence::Job(_) | Occurrence::Step(_) | Occurrence::RunScript(_) => None,
        }
    }
}

impl Subject for Job {
    const KIND: SubjectKind = SubjectKind::Job;

    type View = types::Job;

    fn view_of<'call>(
        occurrence: &'call Occurrence,
        _document: &'call Document,
    ) -> Option<&'call types::Job> {
        match occurrence {
            Occurrence::Job(job) => Some(job),
            Occurrence::DocumentFile | Occurrence::Step(_) | Occurrence::RunScript(_) => None,
        }
    }
}

impl Subject for Step {
    const KIND: SubjectKind = SubjectKind::Step;

    type View = types::Step;

    fn view_of<'call>(
        occurrence: &'call Occurrence,
        _document: &'call Document,
    ) -> Option<&'call types::Step> {
        match occurrence {
            Occurrence::Step(step) => Some(step),
            Occurrence::DocumentFile | Occurrence::Job(_) | Occurrence::RunScript(_) => None,
        }
    }
}

impl Subject for RunScript {
    const KIND: SubjectKind = SubjectKind::RunScript;

    type View = types::RunScript;

    fn view_of<'call>(
        occurrence: &'call Occurrence,
        _document: &'call Document,
    ) -> Option<&'call types::RunScript> {
        match occurrence {
            Occurrence::RunScript(script) => Some(script),
            Occurrence::DocumentFile | Occurrence::Job(_) | Occurrence::Step(_) => None,
        }
    }
}

impl types::RunScript {
    pub fn document_span(&self, start: u32, end: u32) -> Option<types::Span> {
        let text_length = u32::try_from(self.text.len()).ok()?;
        if start > end || end > text_length {
            return None;
        }
        let document_start = if start == text_length {
            self.segments
                .last()
                .map_or(self.span.end, |segment| segment.document.end)
        } else {
            let segment = self
                .segments
                .iter()
                .find(|segment| segment.text.start <= start && start < segment.text.end)?;
            match segment.kind {
                types::SourceSegmentKind::Copied => {
                    segment.document.start + (start - segment.text.start)
                }
                types::SourceSegmentKind::EscapeSequence | types::SourceSegmentKind::LineBreaks => {
                    segment.document.start
                }
            }
        };
        if start == end {
            return Some(types::Span {
                start: document_start,
                end: document_start,
            });
        }
        let segment = self
            .segments
            .iter()
            .find(|segment| segment.text.start < end && end <= segment.text.end)?;
        let document_end = match segment.kind {
            types::SourceSegmentKind::Copied => segment.document.start + (end - segment.text.start),
            types::SourceSegmentKind::EscapeSequence | types::SourceSegmentKind::LineBreaks => {
                segment.document.end
            }
        };
        Some(types::Span {
            start: document_start,
            end: document_end.max(document_start),
        })
    }
}
