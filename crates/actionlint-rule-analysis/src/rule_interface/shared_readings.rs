use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use actionlint_project_model::{CallChains, DocumentId, Project};
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model_queries::{MatrixDomains, matrix_domains_of};

/// What a rule read for one occurrence and needs again for others, for as long as the rule runs
/// over one project.
pub(crate) struct SharedReadings<'project> {
    call_chains: CallChains<'project>,
    matrix_domains: RefCell<HashMap<(DocumentId, Span), Rc<MatrixDomains<'project>>>>,
    /// A `RefCell<HashMap<Key, Rc<Reading>>>` for each pair of types.
    by_types: RefCell<HashMap<TypeId, Rc<dyn Any>>>,
}

impl<'project> SharedReadings<'project> {
    pub(crate) fn new(project: &'project Project) -> Self {
        Self {
            call_chains: CallChains::new(project),
            matrix_domains: RefCell::default(),
            by_types: RefCell::default(),
        }
    }

    pub(crate) fn call_chains(&self) -> &CallChains<'project> {
        &self.call_chains
    }

    pub(crate) fn matrix_domains_of(
        &self,
        document: DocumentId,
        job: &'project Job,
    ) -> Rc<MatrixDomains<'project>> {
        Rc::clone(
            self.matrix_domains
                .borrow_mut()
                .entry((document, job.id.span))
                .or_insert_with(|| Rc::new(matrix_domains_of(job))),
        )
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
                .or_insert_with(|| Rc::new(RefCell::new(HashMap::<Key, Rc<Reading>>::new()))),
        );
        let Ok(readings) = of_these_types.downcast::<RefCell<HashMap<Key, Rc<Reading>>>>() else {
            return Rc::new(read());
        };
        if let Some(known) = readings.borrow().get(&key) {
            return Rc::clone(known);
        }
        let reading = Rc::new(read());
        readings.borrow_mut().insert(key, Rc::clone(&reading));
        reading
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn each_key_of_each_type_is_read_once() {
        let project = Project::default();
        let readings = SharedReadings::new(&project);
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
        let readings = SharedReadings::new(&project);
        let outer = readings.get_or_read(1, || *readings.get_or_read(2, || 20) + 1);
        similar_asserts::assert_eq!(actual: *outer, expected: 21);
    }
}
