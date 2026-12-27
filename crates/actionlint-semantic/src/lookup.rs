use std::collections::BTreeSet;
use std::collections::HashSet;
use std::ops::Range;

use actionlint_actions_expressions::runner_values::ValuesByName;
use actionlint_diagnostics::SpellingCandidates;
use actionlint_diagnostics::source_text::RangeLookup;
use actionlint_diagnostics::source_text::Span;
use actionlint_diagnostics::source_text::ValuesByKey;
use actionlint_diagnostics::source_text::positions_between;
use actionlint_workflow_documents::model::AliasUseSite;
use actionlint_workflow_documents::model::Document;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepSequenceItem;
use actionlint_workflow_documents::model::StepSequenceItems;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::step_sequences_of;
use actionlint_workflow_documents::model::steps_in_sequence;

use crate::documents::ProjectDocument;
use crate::step_sites::StepPosition;
use crate::step_sites::StepSite;
use crate::uses_sites::UsesSite;
use crate::uses_sites::UsesSiteId;
use crate::uses_sites::uses_site_of_job;
use crate::uses_sites::uses_site_of_step;

/// The place of a step in the model of its document.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StepPath {
    /// The position of the job among the jobs. A step of a composite action has none.
    job: Option<usize>,
    item: usize,
    /// The positions that lead from a `parallel` group at `item` to the step.
    inside_parallel_group: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UsesPath {
    Step { number: usize },
    Job { position: usize },
}

/// Finds a step by its number and a `uses:` value by its id without a look at the others.
///
/// The steps are numbered in the order of [`step_sequences_of`] and of
/// [`steps_in_sequence`][steps].
///
/// [steps]: actionlint_workflow_documents::model::steps_in_sequence
#[derive(Debug, Clone, Default)]
pub(crate) struct StepPathsAndCalls {
    steps: Vec<StepPath>,
    /// In the order of the ids.
    calls: Vec<(UsesSiteId, UsesPath)>,
}

/// Finds a step or a job by a place or an id without a look at the others.
#[derive(Debug, Clone, Default)]
pub(crate) struct StepAndJobLookup {
    steps_by_span: RangeLookup,
    steps_by_anchored_node: AnchoredNodes,
    steps_by_id: ValuesByName<usize>,
    jobs_by_span: RangeLookup,
    jobs_by_span_of_id: RangeLookup,
    jobs_by_anchored_node: AnchoredNodes,
    jobs_by_id: ValuesByName<usize>,
    job_ids_by_spelling: SpellingCandidates<String>,
    /// The positions of the jobs that each job needs.
    needed_jobs: Vec<Vec<usize>>,
    /// The calls that stand at each place, those of steps before those of jobs.
    uses_by_place: ValuesByKey<Span, UsesPath>,
}

/// The nodes that YAML aliases inside steps or inside jobs repeat.
#[derive(Debug, Clone, Default)]
struct AnchoredNodes {
    nodes: RangeLookup,
    /// The number of the step or job that repeats each node, and the alias that does.
    repeated_by: Vec<(usize, Span)>,
}

impl AnchoredNodes {
    fn of<'model>(alias_uses: impl IntoIterator<Item = (usize, &'model AliasUseSite)>) -> Self {
        let mut anchored = Vec::new();
        let mut repeated_by = Vec::new();
        for (number, alias_use) in alias_uses {
            anchored.push(alias_use.anchored_node);
            repeated_by.push((number, alias_use.alias));
        }
        Self {
            nodes: RangeLookup::of_spans(anchored),
            repeated_by,
        }
    }

    /// The number of each step or job that repeats `place`, with the alias that does.
    fn that_repeat(&self, place: Span) -> impl Iterator<Item = (usize, Span)> {
        self.nodes
            .containing(place)
            .filter_map(|number| self.repeated_by.get(number).copied())
    }
}

fn jobs_of(model: &Document) -> &[Job] {
    match model {
        Document::WorkflowFile(workflow) => workflow
            .jobs
            .as_ref()
            .map_or(&[], |jobs| jobs.jobs.as_slice()),
        Document::ActionManifestFile(_) => &[],
    }
}

fn paths_in_group(
    items: &[StepSequenceItem],
    group: &StepPath,
    add: &mut impl FnMut(StepPath, &Step),
) {
    for (index, item) in items.iter().enumerate() {
        let mut path = group.clone();
        path.inside_parallel_group.push(index);
        match item {
            StepSequenceItem::Step(step) => add(path, step),
            StepSequenceItem::Parallel(nested) => paths_in_group(&nested.steps, &path, add),
        }
    }
}

fn paths_in_sequence(
    job: Option<usize>,
    items: StepSequenceItems<'_>,
    add: &mut impl FnMut(StepPath, &Step),
) {
    let path_of_item = |item| StepPath {
        job,
        item,
        inside_parallel_group: Vec::new(),
    };
    match items {
        StepSequenceItems::StepsOnly(steps) => {
            for (item, step) in steps.iter().enumerate() {
                add(path_of_item(item), step);
            }
        }
        StepSequenceItems::WithParallelGroups(items) => {
            for (index, item) in items.iter().enumerate() {
                match item {
                    StepSequenceItem::Step(step) => add(path_of_item(index), step),
                    StepSequenceItem::Parallel(parallel) => {
                        paths_in_group(&parallel.steps, &path_of_item(index), add);
                    }
                }
            }
        }
    }
}

impl StepPathsAndCalls {
    pub(crate) fn of(document: &ProjectDocument) -> Self {
        let Some(model) = document.model() else {
            return Self::default();
        };
        let mut found = Self::default();
        let jobs = jobs_of(model);
        let mut first_unread_job = 0;
        for sequence in step_sequences_of(model) {
            let job = match sequence.owner {
                StepSequenceOwner::Job { job, .. } => {
                    let position = (first_unread_job..jobs.len())
                        .find(|position| std::ptr::eq(&jobs[*position], job));
                    first_unread_job = position.map_or(first_unread_job, |position| position + 1);
                    position
                }
                StepSequenceOwner::CompositeAction { .. } => None,
            };
            paths_in_sequence(job, sequence.items, &mut |path, step| {
                let number = found.steps.len();
                found.steps.push(path);
                found.calls.extend(
                    uses_site_of_step(document.id(), step)
                        .map(|site| (site.id, UsesPath::Step { number })),
                );
            });
        }
        found
            .calls
            .extend(jobs.iter().enumerate().filter_map(|(position, job)| {
                let site = uses_site_of_job(document.id(), job)?;
                Some((site.id, UsesPath::Job { position }))
            }));
        found.calls.sort_by_key(|(id, _)| *id);
        found
    }

    fn call(&self, id: UsesSiteId) -> Option<UsesPath> {
        let first = self.calls.partition_point(|(other, _)| *other < id);
        self.calls
            .get(first)
            .filter(|(found, _)| *found == id)
            .map(|(_, path)| *path)
    }
}

impl StepAndJobLookup {
    pub(crate) fn of(document: &ProjectDocument) -> Self {
        let Some(model) = document.model() else {
            return Self::default();
        };
        let mut lookup = Self::default();
        let jobs = jobs_of(model);
        lookup.jobs_by_span = RangeLookup::of_spans(jobs.iter().map(|job| job.span));
        lookup.jobs_by_span_of_id = RangeLookup::of_spans(jobs.iter().map(|job| job.id.span));
        for (position, job) in jobs.iter().enumerate() {
            lookup.jobs_by_id.add(&job.id.value, position);
        }
        lookup.job_ids_by_spelling =
            SpellingCandidates::new(jobs.iter().map(|job| job.id.value.clone()));
        lookup.needed_jobs = jobs
            .iter()
            .map(|job| {
                job.needs
                    .iter()
                    .flat_map(|needs| &needs.job_ids)
                    .filter_map(|needed| lookup.position_of_job_named(jobs, &needed.value))
                    .collect()
            })
            .collect();
        lookup.jobs_by_anchored_node =
            AnchoredNodes::of(jobs.iter().enumerate().flat_map(|(position, job)| {
                job.alias_uses.iter().map(move |site| (position, site))
            }));
        let mut step_spans = Vec::new();
        let mut alias_uses_of_steps: Vec<(usize, AliasUseSite)> = Vec::new();
        let steps = step_sequences_of(model)
            .into_iter()
            .flat_map(|sequence| steps_in_sequence(sequence.items));
        for (number, step) in steps.enumerate() {
            step_spans.push(step.span);
            alias_uses_of_steps.extend(step.alias_uses.iter().map(|site| (number, *site)));
            if let Some(id) = &step.id {
                lookup.steps_by_id.add(&id.value, number);
            }
            lookup.add_uses(
                uses_site_of_step(document.id(), step),
                UsesPath::Step { number },
            );
        }
        lookup.steps_by_span = RangeLookup::of_spans(step_spans);
        lookup.steps_by_anchored_node = AnchoredNodes::of(
            alias_uses_of_steps
                .iter()
                .map(|(number, site)| (*number, site)),
        );
        for (position, job) in jobs.iter().enumerate() {
            lookup.add_uses(
                uses_site_of_job(document.id(), job),
                UsesPath::Job { position },
            );
        }
        lookup
    }

    fn add_uses(&mut self, site: Option<UsesSite<'_>>, path: UsesPath) {
        if let Some(site) = site {
            self.uses_by_place
                .add(site.specification.occurrence_span(), path);
        }
    }

    fn position_of_job_named(&self, jobs: &[Job], name: &str) -> Option<usize> {
        self.jobs_by_id.all(name).iter().copied().find(|position| {
            jobs.get(*position)
                .is_some_and(|job| job.id.value.eq_ignore_ascii_case(name))
        })
    }

    fn position_of_job(&self, job: &Job) -> Option<usize> {
        self.jobs_by_span_of_id.first_equal_to(job.id.span)
    }

    /// The position of a job and of each job that it needs, itself or through others, each once.
    fn jobs_reached_from(&self, first: usize) -> impl Iterator<Item = usize> {
        let mut found = vec![false; self.needed_jobs.len()];
        let mut unread = vec![first];
        std::iter::from_fn(move || {
            loop {
                let position = unread.pop()?;
                if !std::mem::replace(&mut found[position], true) {
                    unread.extend(&self.needed_jobs[position]);
                    return Some(position);
                }
            }
        })
    }
}

impl ProjectDocument {
    /// The numbers of the steps of one sequence.
    fn numbers_of_steps_of_sequence(&self, owner: StepSequenceOwner<'_>) -> Range<usize> {
        let job = match owner {
            StepSequenceOwner::Job { job, .. } => {
                match self.step_and_job_lookup().position_of_job(job) {
                    Some(position) => Some(position),
                    None => return 0..0,
                }
            }
            StepSequenceOwner::CompositeAction { .. } => None,
        };
        positions_between(
            &self.step_paths_and_calls().steps,
            |step| step.job < job,
            |step| step.job > job,
        )
    }

    /// The numbers of the steps in the items before a position of one sequence.
    pub(crate) fn numbers_of_steps_before(
        &self,
        owner: StepSequenceOwner<'_>,
        position: StepPosition<'_>,
    ) -> Range<usize> {
        let (StepPosition::Sequential { earlier }
        | StepPosition::InsideParallelGroup {
            earlier_than_group: earlier,
        }) = position;
        let item_count = match earlier {
            StepSequenceItems::StepsOnly(steps) => steps.len(),
            StepSequenceItems::WithParallelGroups(items) => items.len(),
        };
        let sequence = self.numbers_of_steps_of_sequence(owner);
        let earlier = positions_between(
            &self.step_paths_and_calls().steps[sequence.clone()],
            |_| false,
            |step| step.item >= item_count,
        );
        sequence.start..sequence.start + earlier.end
    }

    pub(crate) fn step_site_numbered(&self, number: usize) -> Option<StepSite<'_>> {
        let path = self.step_paths_and_calls().steps.get(number)?;
        let owner = match (self.model()?, path.job) {
            (Document::WorkflowFile(workflow), Some(position)) => StepSequenceOwner::Job {
                workflow,
                job: workflow.jobs.as_ref()?.jobs.get(position)?,
            },
            (Document::ActionManifestFile(manifest), None) => {
                StepSequenceOwner::CompositeAction { manifest }
            }
            (Document::WorkflowFile(_), None) | (Document::ActionManifestFile(_), Some(_)) => {
                return None;
            }
        };
        let (step, position) = match owner.step_sequence()?.items {
            StepSequenceItems::StepsOnly(steps) => (
                steps.get(path.item)?,
                StepPosition::Sequential {
                    earlier: StepSequenceItems::StepsOnly(steps.get(..path.item)?),
                },
            ),
            StepSequenceItems::WithParallelGroups(items) => {
                let earlier = StepSequenceItems::WithParallelGroups(items.get(..path.item)?);
                let mut item = items.get(path.item)?;
                for index in &path.inside_parallel_group {
                    let StepSequenceItem::Parallel(parallel) = item else {
                        return None;
                    };
                    item = parallel.steps.get(*index)?;
                }
                let StepSequenceItem::Step(step) = item else {
                    return None;
                };
                let position = if path.inside_parallel_group.is_empty() {
                    StepPosition::Sequential { earlier }
                } else {
                    StepPosition::InsideParallelGroup {
                        earlier_than_group: earlier,
                    }
                };
                (step.as_ref(), position)
            }
        };
        Some(StepSite {
            document: self,
            owner,
            step,
            position,
        })
    }

    /// The first step whose text holds `span`.
    pub fn first_step_around(&self, span: Span) -> Option<StepSite<'_>> {
        self.step_and_job_lookup()
            .steps_by_span
            .first_containing(span)
            .and_then(|number| self.step_site_numbered(number))
    }

    /// Every step whose text holds `span`, or that repeats it through a YAML alias.
    pub(crate) fn step_sites_that_hold(&self, span: Span) -> Vec<StepSite<'_>> {
        let lookup = self.step_and_job_lookup();
        let numbers: BTreeSet<usize> = lookup
            .steps_by_span
            .containing(span)
            .chain(
                lookup
                    .steps_by_anchored_node
                    .that_repeat(span)
                    .map(|(number, _)| number),
            )
            .collect();
        numbers
            .into_iter()
            .filter_map(|number| self.step_site_numbered(number))
            .collect()
    }

    /// Every job whose value holds `span` outside the steps of that job, or that repeats it there
    /// through a YAML alias.
    pub(crate) fn jobs_that_hold_outside_their_steps(&self, span: Span) -> Vec<&Job> {
        let lookup = self.step_and_job_lookup();
        let steps = &self.step_paths_and_calls().steps;
        let jobs_with_a_step_around = |place: Span| -> HashSet<usize> {
            lookup
                .steps_by_span
                .containing(place)
                .filter_map(|number| steps.get(number)?.job)
                .collect()
        };
        let in_a_step = jobs_with_a_step_around(span);
        let holding_or_repeating: BTreeSet<usize> = lookup
            .jobs_by_span
            .containing(span)
            .chain(
                lookup
                    .jobs_by_anchored_node
                    .that_repeat(span)
                    .filter(|(position, alias)| !jobs_with_a_step_around(*alias).contains(position))
                    .map(|(position, _)| position),
            )
            .collect();
        holding_or_repeating
            .into_iter()
            .filter(|position| !in_a_step.contains(position))
            .filter_map(|position| self.job_at_position(position))
            .collect()
    }

    pub fn first_step_at(&self, step_span: Span) -> Option<StepSite<'_>> {
        self.step_and_job_lookup()
            .steps_by_span
            .first_equal_to(step_span)
            .and_then(|number| self.step_site_numbered(number))
    }

    /// The first job whose value holds `span`.
    pub fn first_job_around(&self, span: Span) -> Option<&Job> {
        self.job_at_position(
            self.step_and_job_lookup()
                .jobs_by_span
                .first_containing(span)?,
        )
    }

    /// The first job whose value or id holds `span`.
    pub fn first_job_with_its_id_around(&self, span: Span) -> Option<&Job> {
        let lookup = self.step_and_job_lookup();
        [&lookup.jobs_by_span, &lookup.jobs_by_span_of_id]
            .into_iter()
            .filter_map(|jobs| jobs.first_containing(span))
            .min()
            .and_then(|position| self.job_at_position(position))
    }

    fn job_at_position(&self, position: usize) -> Option<&Job> {
        self.model().and_then(|model| jobs_of(model).get(position))
    }

    /// The jobs whose id is `id` when neither has a case.
    pub(crate) fn jobs_with_id(&self, id: &str) -> impl Iterator<Item = &Job> {
        self.step_and_job_lookup()
            .jobs_by_id
            .all(id)
            .iter()
            .filter_map(|position| self.job_at_position(*position))
    }

    /// The first job whose id is `name` apart from ASCII case.
    pub fn job_named(&self, name: &str) -> Option<&Job> {
        let jobs = self.model().map(jobs_of)?;
        jobs.get(
            self.step_and_job_lookup()
                .position_of_job_named(jobs, name)?,
        )
    }

    pub fn job_ids_by_spelling(&self) -> &SpellingCandidates<String> {
        &self.step_and_job_lookup().job_ids_by_spelling
    }

    /// Whether `job` is `other` or needs it, itself or through other jobs.
    pub fn is_or_needs_the_job(&self, job: &Job, other: &Job) -> bool {
        let lookup = self.step_and_job_lookup();
        let (Some(first), Some(wanted)) =
            (lookup.position_of_job(job), lookup.position_of_job(other))
        else {
            return false;
        };
        lookup.jobs_reached_from(first).any(|job| job == wanted)
    }

    /// The steps of every sequence whose id is `id` when neither has a case.
    pub(crate) fn steps_with_id(&self, id: &str) -> impl Iterator<Item = &Step> {
        self.step_and_job_lookup()
            .steps_by_id
            .all(id)
            .iter()
            .filter_map(|number| self.step_site_numbered(*number))
            .map(|site| site.step)
    }

    /// The steps of one sequence whose id is `id` when neither has a case.
    pub fn steps_of_sequence_with_id(
        &self,
        owner: StepSequenceOwner<'_>,
        id: &str,
    ) -> impl Iterator<Item = &Step> {
        self.numbered_steps_with_id(self.numbers_of_steps_of_sequence(owner), id)
    }

    /// The steps before a position of one sequence whose id is `id` when neither has a case.
    pub fn earlier_steps_with_id(
        &self,
        owner: StepSequenceOwner<'_>,
        position: StepPosition<'_>,
        id: &str,
    ) -> impl Iterator<Item = &Step> {
        self.numbered_steps_with_id(self.numbers_of_steps_before(owner, position), id)
    }

    fn numbered_steps_with_id(
        &self,
        wanted: Range<usize>,
        id: &str,
    ) -> impl Iterator<Item = &Step> {
        let numbers = self.step_and_job_lookup().steps_by_id.all(id);
        let wanted = positions_between(
            numbers,
            |number| *number < wanted.start,
            |number| *number >= wanted.end,
        );
        numbers[wanted]
            .iter()
            .filter_map(|number| self.step_site_numbered(*number))
            .map(|site| site.step)
    }

    pub(crate) fn uses_site(&self, id: UsesSiteId) -> Option<UsesSite<'_>> {
        self.uses_site_at_path(self.step_paths_and_calls().call(id)?)
    }

    /// The calls that stand at `place`, as [`calls_at`][crate::calls_at] gives them.
    pub(crate) fn uses_sites_standing_at(&self, place: Span) -> Vec<UsesSite<'_>> {
        self.step_and_job_lookup()
            .uses_by_place
            .all(&place)
            .iter()
            .filter_map(|path| self.uses_site_at_path(*path))
            .collect()
    }

    pub(crate) fn calling_step(&self, call: UsesSiteId) -> Option<StepSite<'_>> {
        match self.step_paths_and_calls().call(call)? {
            UsesPath::Step { number } => self.step_site_numbered(number),
            UsesPath::Job { .. } => None,
        }
    }

    pub(crate) fn calling_job(&self, call: UsesSiteId) -> Option<&Job> {
        match self.step_paths_and_calls().call(call)? {
            UsesPath::Job { position } => self.job_at_position(position),
            UsesPath::Step { .. } => None,
        }
    }

    fn uses_site_at_path(&self, path: UsesPath) -> Option<UsesSite<'_>> {
        match path {
            UsesPath::Step { number } => {
                uses_site_of_step(self.id(), self.step_site_numbered(number)?.step)
            }
            UsesPath::Job { position } => {
                uses_site_of_job(self.id(), self.job_at_position(position)?)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::source_text::Span;
    use actionlint_workflow_documents::model::DocumentKind;

    use crate::DocumentRole;
    use crate::ProjectBuilder;
    use crate::ProjectDocument;

    #[test]
    fn the_step_around_a_place_is_known_from_the_lookup_alone() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "ci.yml",
                include_str!("fixtures/two-steps-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let document = &project.documents()[0];
        let start = document.source().text().find("echo second").unwrap();
        let place = Span::between_offsets_saturating(start, start + 4);
        let has_a_step_there =
            |document: &ProjectDocument| document.first_step_around(place).is_some();
        similar_asserts::assert_eq!(
            actual: [
                has_a_step_there(document),
                has_a_step_there(&document.clone().with_empty_step_and_job_lookups()),
            ],
            expected: [true, false]
        );
    }

    #[test]
    fn a_document_reads_each_lookup_when_something_first_asks_for_it() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "ci.yml",
                include_str!("fixtures/two-steps-workflow.yml"),
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let document = &project.documents()[0];
        let after_loading = document.lookups_that_are_read();
        let first_step = document.step_site_numbered(0).unwrap();
        let after_a_step_by_its_number = document.lookups_that_are_read();
        document.first_step_around(first_step.step.span).unwrap();
        let after_a_step_by_its_place = document.lookups_that_are_read();
        similar_asserts::assert_eq!(
            actual: [
                after_loading,
                after_a_step_by_its_number,
                after_a_step_by_its_place,
            ],
            expected: [
                [false, false, false],
                [true, false, false],
                [true, true, false],
            ]
        );
    }

    #[test]
    fn each_job_is_reached_once_when_every_job_needs_all_the_earlier_ones() {
        let reached = [10, 200].map(|job_count: usize| {
            let jobs: String = (0..job_count)
                .map(|number| {
                    let needs: Vec<String> =
                        (0..number).map(|earlier| format!("job{earlier}")).collect();
                    format!("  job{number}: {{needs: [{}]}}\n", needs.join(", "))
                })
                .collect();
            let mut builder = ProjectBuilder::new();
            let workflow = builder
                .add_document(
                    "ci.yml",
                    include_str!("fixtures/needs-of-every-earlier-job-to-fill-workflow.yml")
                        .replace("  JOBS\n", &jobs),
                    DocumentKind::Workflow,
                    DocumentRole::WorkflowInWorkflowsDirectory,
                )
                .unwrap();
            let project = builder.build();
            let lookup = project.document(workflow).unwrap().step_and_job_lookup();
            lookup.jobs_reached_from(job_count - 1).count()
        });
        similar_asserts::assert_eq!(actual: reached, expected: [10, 200]);
    }
}
