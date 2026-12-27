use std::any::Any;
use std::any::TypeId;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use actionlint_project_model::CallChains;
use actionlint_project_model::DocumentId;
use actionlint_project_model::MatricesOfJobs;
use actionlint_project_model::MatrixOfJob;
use actionlint_project_model::Project;
use actionlint_project_model::ReadingsByKey;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model_queries::MatrixDomains;

/// What a rule read for one occurrence and needs again for others, for as long as the rule runs
/// over one project.
pub(crate) struct SharedReadings<'project> {
    call_chains: CallChains<'project>,
    matrices_of_jobs: Rc<MatricesOfJobs<'project>>,
    /// A `ReadingsByKey<Key, Reading>` for each pair of types.
    by_types: RefCell<HashMap<TypeId, Rc<dyn Any>>>,
}

impl<'project> SharedReadings<'project> {
    pub(crate) fn new(
        project: &'project Project,
        matrices_of_jobs: Rc<MatricesOfJobs<'project>>,
    ) -> Self {
        Self {
            call_chains: CallChains::new(project),
            matrices_of_jobs,
            by_types: RefCell::default(),
        }
    }

    pub(crate) fn call_chains(&self) -> &CallChains<'project> {
        &self.call_chains
    }

    pub(crate) fn matrices_of_jobs(&self) -> &MatricesOfJobs<'project> {
        &self.matrices_of_jobs
    }

    pub(crate) fn matrix_of_job(
        &self,
        document: DocumentId,
        job: &'project Job,
    ) -> Rc<MatrixOfJob<'project>> {
        self.matrices_of_jobs.of_job(document, job)
    }

    pub(crate) fn matrix_domains_of(
        &self,
        document: DocumentId,
        job: &'project Job,
    ) -> Rc<MatrixDomains<'project>> {
        self.matrix_of_job(document, job).domains()
    }

    pub(crate) fn get_or_read<Key: Eq + Hash + 'static, Reading: 'static>(
        &self,
        key: Key,
        read: impl FnOnce() -> Reading,
    ) -> Rc<Reading> {
        let of_these_types = Rc::clone(
            self.by_types
                .borrow_mut()
                .entry(TypeId::of::<(Key, Reading)>())
                .or_insert_with(|| Rc::new(ReadingsByKey::<Key, Reading>::default())),
        );
        match of_these_types.downcast::<ReadingsByKey<Key, Reading>>() {
            Ok(readings) => readings.get_or_read(key, read),
            Err(_) => Rc::new(read()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use actionlint_project_model::DocumentRole;
    use actionlint_project_model::ProjectBuilder;
    use actionlint_workflow_documents::model::DocumentKind;

    use super::*;

    #[test]
    fn every_rule_shares_the_matrix_domains_of_a_job() {
        let mut builder = ProjectBuilder::new();
        let workflow = builder
            .add_document(
                "ci.yml",
                include_str!("fixtures/job-with-a-matrix-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let job = project
            .document(workflow)
            .unwrap()
            .job_named("test")
            .unwrap();
        let matrices_of_jobs = Rc::new(MatricesOfJobs::default());
        let of_one_rule = SharedReadings::new(&project, Rc::clone(&matrices_of_jobs));
        let of_another_rule = SharedReadings::new(&project, matrices_of_jobs);
        let domains = of_one_rule.matrix_domains_of(workflow, job);
        let names: Vec<&str> = match domains.as_ref() {
            MatrixDomains::Keys(keys) => keys.iter().map(|key| key.name.as_str()).collect(),
            MatrixDomains::NoMatrix | MatrixDomains::Undetermined => Vec::new(),
        };
        similar_asserts::assert_eq!(actual: names, expected: ["system"]);
        similar_asserts::assert_eq!(
            actual: [&of_one_rule, &of_another_rule]
                .map(|readings| Rc::ptr_eq(&domains, &readings.matrix_domains_of(workflow, job))),
            expected: [true, true]
        );
    }

    #[test]
    fn each_key_of_each_type_is_read_once() {
        let project = Project::default();
        let readings = SharedReadings::new(&project, Rc::default());
        let read_count = Cell::new(0);
        let length_of = |text: &'static str| {
            *readings.get_or_read(text, || {
                read_count.set(read_count.get() + 1);
                text.len()
            })
        };
        similar_asserts::assert_eq!(
            actual: ["steps", "id", "steps", "steps", "id"].map(length_of),
            expected: [5, 2, 5, 5, 2]
        );
        similar_asserts::assert_eq!(actual: read_count.get(), expected: 2);
        similar_asserts::assert_eq!(
            actual: *readings.get_or_read("steps", || "another type".to_owned()),
            expected: "another type"
        );
    }

    #[test]
    fn a_reading_may_ask_for_another_reading_of_the_same_type() {
        let project = Project::default();
        let readings = SharedReadings::new(&project, Rc::default());
        let outer = readings.get_or_read(1, || *readings.get_or_read(2, || 20) + 1);
        similar_asserts::assert_eq!(actual: *outer, expected: 21);
    }
}
