use crate::bindings::actionlint::plugin::types::{self, Document, Occurrence, RuleSubject};

pub trait Subject {
    const NAME: &'static str;

    const READS_RUN_SCRIPTS: bool;

    type View;

    fn rule_subject(script_languages: &[&str]) -> RuleSubject;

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
    const NAME: &'static str = "document-file";

    const READS_RUN_SCRIPTS: bool = false;

    type View = Document;

    fn rule_subject(_script_languages: &[&str]) -> RuleSubject {
        RuleSubject::DocumentFile
    }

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
    const NAME: &'static str = "job";

    const READS_RUN_SCRIPTS: bool = false;

    type View = types::Job;

    fn rule_subject(_script_languages: &[&str]) -> RuleSubject {
        RuleSubject::Job
    }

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
    const NAME: &'static str = "step";

    const READS_RUN_SCRIPTS: bool = false;

    type View = types::Step;

    fn rule_subject(_script_languages: &[&str]) -> RuleSubject {
        RuleSubject::Step
    }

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
    const NAME: &'static str = "run-script";

    const READS_RUN_SCRIPTS: bool = true;

    type View = types::RunScript;

    fn rule_subject(script_languages: &[&str]) -> RuleSubject {
        RuleSubject::RunScript(
            script_languages
                .iter()
                .map(|language| (*language).to_owned())
                .collect(),
        )
    }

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
