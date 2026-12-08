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

impl Subject for DocumentFile {
    const KIND: SubjectKind = SubjectKind::DocumentFile;

    type View = Document;

    fn view_of<'call>(
        occurrence: &'call Occurrence,
        document: &'call Document,
    ) -> Option<&'call Document> {
        match occurrence {
            Occurrence::DocumentFile => Some(document),
            Occurrence::Job(_) | Occurrence::Step(_) => None,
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
            Occurrence::DocumentFile | Occurrence::Step(_) => None,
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
            Occurrence::DocumentFile | Occurrence::Job(_) => None,
        }
    }
}
