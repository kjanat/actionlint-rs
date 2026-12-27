use std::cell::RefCell;
use std::rc::Rc;

use crate::analysis::analyze;
use crate::interface::Reporter;
use crate::interface::Rule;
use crate::interface::RuleContext;
use crate::interface::RuleMetadata;
use crate::interface::Subject;
use crate::interface::SubjectView;
use crate::runner::RuleSet;
use actionlint_project_model::Project;

struct KeepsWhatItReads<S: Subject, Reading> {
    read: fn(&RuleContext<'_, S>) -> Reading,
    readings: Rc<RefCell<Vec<Reading>>>,
}

impl<S: Subject, Reading> Rule for KeepsWhatItReads<S, Reading> {
    type Subject = S;

    const METADATA: RuleMetadata = RuleMetadata::new("keeps-what-it-reads", "test rule", &[]);

    fn check<'project>(
        &self,
        _subject: &SubjectView<'project, S>,
        context: &RuleContext<'project, S>,
        _report: &mut Reporter,
    ) {
        self.readings.borrow_mut().push((self.read)(context));
    }
}

/// What a rule on the subject reads from the context of each occurrence, in the order in which the
/// analysis runs the rule on them.
pub(crate) fn readings_of_each_occurrence<S: Subject, Reading: 'static>(
    project: &Project,
    read: fn(&RuleContext<'_, S>) -> Reading,
) -> Vec<Reading> {
    let readings = Rc::new(RefCell::new(Vec::new()));
    let rules = RuleSet::new()
        .with_rule(KeepsWhatItReads {
            read,
            readings: Rc::clone(&readings),
        })
        .unwrap();
    analyze(project, &rules);
    readings.take()
}
