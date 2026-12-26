use std::cell::RefCell;
use std::rc::Rc;

use actionlint_project_model::Project;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::Subject;
use actionlint_rule_analysis::rule_interface::SubjectView;
use actionlint_rule_analysis::rule_runner::RuleSet;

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
