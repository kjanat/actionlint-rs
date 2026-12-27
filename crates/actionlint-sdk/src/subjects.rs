use crate::bindings::actionlint::plugin::types::Document;
use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::bindings::actionlint::plugin::types::RuleSubject;
use crate::bindings::actionlint::plugin::types::{self};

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
