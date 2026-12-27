use std::collections::BTreeSet;

use actionlint_actions_expressions::syntax::Expression;
use actionlint_actions_expressions::syntax::ExpressionKind;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::rules::invalid_job_id_wording;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_workflow_documents::lowering::LoweringProblemKind;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Workflow;

use crate::editor_features::document_snapshot::DocumentSnapshot;
use crate::editor_features::navigation_links::context_chain;
use crate::editor_features::navigation_links::job_named;
use crate::editor_features::rename::RenameRefusal;
use crate::editor_features::rename::SymbolOccurrences;

const WORDS_THAT_YAML_READS_AS_NULL_OR_A_BOOLEAN: [&str; 3] = ["null", "true", "false"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobContext {
    Needs,
    Jobs,
}

impl JobContext {
    fn read_by(expression: &Expression) -> Option<Self> {
        let ExpressionKind::ContextAccess(identifier) = &expression.kind else {
            return None;
        };
        match identifier.case_insensitive_name().as_str() {
            "needs" => Some(Self::Needs),
            "jobs" => Some(Self::Jobs),
            _ => None,
        }
    }

    fn contains(self, owner: ExpressionOwner<'_>, id: &str) -> bool {
        match self {
            Self::Jobs => true,
            Self::Needs => job_of(owner).is_some_and(|reader| {
                needed_ids(reader).any(|needed| needed.value.eq_ignore_ascii_case(id))
            }),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Needs => "needs",
            Self::Jobs => "jobs",
        }
    }
}

enum ContextRead {
    JobNamed {
        context: JobContext,
        id: String,
        span: Option<Span>,
    },
    ComputedKey {
        context: JobContext,
        span: Span,
    },
    WholeContext {
        context: JobContext,
        span: Span,
    },
}

fn context_reads(occurrence: &ExpressionOccurrence<'_>) -> Vec<ContextRead> {
    let embedded = occurrence.expression;
    let placed = |span: Span| {
        embedded
            .source_span_of(span)
            .unwrap_or(embedded.delimited_span)
    };
    let mut reads = Vec::new();
    let mut read_through_a_key: BTreeSet<Span> = BTreeSet::new();
    for expression in embedded.expression.self_and_descendants_in_preorder() {
        if let ExpressionKind::ObjectFilter { receiver } = &expression.kind
            && JobContext::read_by(receiver.without_enclosing_parentheses()).is_some()
        {
            read_through_a_key.insert(receiver.without_enclosing_parentheses().span);
        } else if let ExpressionKind::PropertyDereference { receiver, .. }
        | ExpressionKind::IndexAccess {
            operand: receiver, ..
        } = &expression.kind
            && let Some(context) = JobContext::read_by(receiver.without_enclosing_parentheses())
        {
            read_through_a_key.insert(receiver.without_enclosing_parentheses().span);
            let named =
                context_chain(expression).and_then(|(_, segments)| segments.into_iter().next());
            reads.push(match named {
                Some((id, span)) => ContextRead::JobNamed {
                    context,
                    id,
                    span: embedded.source_span_of(span),
                },
                None => ContextRead::ComputedKey {
                    context,
                    span: placed(expression.span),
                },
            });
        } else if let Some(context) = JobContext::read_by(expression)
            && !read_through_a_key.contains(&expression.span)
        {
            reads.push(ContextRead::WholeContext {
                context,
                span: placed(expression.span),
            });
        }
    }
    reads
}

fn compares_the_running_job_with(expression: &Expression, id: &str) -> bool {
    let ExpressionKind::Comparison { left, right, .. } = &expression.kind else {
        return false;
    };
    let is_the_running_job = |side: &Expression| {
        context_chain(side).is_some_and(|(context, segments)| {
            context == "github"
                && matches!(segments.as_slice(), [(key, _)] if key.eq_ignore_ascii_case("job"))
        })
    };
    let is_the_id = |side: &Expression| matches!(&side.without_enclosing_parentheses().kind, ExpressionKind::StringLiteral(text) if text.eq_ignore_ascii_case(id));
    is_the_running_job(left) && is_the_id(right) || is_the_running_job(right) && is_the_id(left)
}

fn job_of(owner: ExpressionOwner<'_>) -> Option<&Job> {
    match owner {
        ExpressionOwner::Job { job, .. } => Some(job),
        ExpressionOwner::Step(site) => match site.owner {
            StepSequenceOwner::Job { job, .. } => Some(job),
            StepSequenceOwner::CompositeAction { .. } => None,
        },
        ExpressionOwner::Workflow { .. } | ExpressionOwner::ActionManifest { .. } => None,
    }
}

fn needed_ids(job: &Job) -> impl Iterator<Item = &Spanned<String>> {
    job.needs.iter().flat_map(|needs| &needs.job_ids)
}

fn refusal(statement: String, help: String) -> RenameRefusal {
    DiagnosticWording::stating(statement).with_help(help).into()
}

struct JobReference {
    id: String,
    span: Span,
    text_span: Option<Span>,
}

struct JobIdIndex<'project> {
    snapshot: &'project DocumentSnapshot,
    workflow: &'project Workflow,
    jobs: &'project [Job],
    expressions: &'project [ExpressionOccurrence<'project>],
    references: Vec<JobReference>,
}

pub(crate) fn job_id_occurrences_at(
    snapshot: &DocumentSnapshot,
    graph_and_expressions: &CallGraphAndTypedExpressions<'_>,
    cursor: ByteOffset,
    new_id: Option<&str>,
) -> Result<Option<SymbolOccurrences>, RenameRefusal> {
    let Some(workflow) = snapshot.document().workflow() else {
        return Ok(None);
    };
    let jobs = workflow
        .jobs
        .as_ref()
        .map_or(&[][..], |jobs| jobs.jobs.as_slice());
    let expressions = graph_and_expressions.expressions().expression_occurrences();
    let in_needs = jobs.iter().flat_map(needed_ids).map(|needed| JobReference {
        id: needed.value.clone(),
        span: needed.span,
        text_span: needed.text_span,
    });
    let in_expressions = expressions.iter().flat_map(|occurrence| {
        context_reads(occurrence)
            .into_iter()
            .filter_map(move |read| {
                let ContextRead::JobNamed { context, id, span } = read else {
                    return None;
                };
                let span = span?;
                context
                    .contains(occurrence.owner, &id)
                    .then_some(JobReference {
                        id,
                        span,
                        text_span: Some(span),
                    })
            })
    });
    let index = JobIdIndex {
        snapshot,
        workflow,
        jobs,
        expressions,
        references: in_needs.chain(in_expressions).collect(),
    };
    let Some((job, span_at_cursor)) = index.job_at(cursor)? else {
        return Ok(None);
    };
    let spans = index.spans_to_rename(job, new_id)?;
    if let Some(new_id) = new_id {
        index.check_new_id(job, new_id)?;
    }
    Ok(Some(SymbolOccurrences {
        name: job.id.value.clone(),
        span_at_cursor,
        spans,
    }))
}

impl<'project> JobIdIndex<'project> {
    fn job_at(&self, cursor: ByteOffset) -> Result<Option<(&'project Job, Span)>, RenameRefusal> {
        let touches = |span: Span| span.start() <= cursor && cursor <= span.end();
        if let Some(job) = self.jobs.iter().find(|job| touches(job.id.span)) {
            return Ok(Some((
                job,
                self.written_id(job, job.id.text_span, job.id.span)?,
            )));
        }
        for problem in &self.snapshot.document().problems().lowering_problems {
            if let LoweringProblemKind::DuplicateKey {
                first_occurrence, ..
            } = problem.kind
                && touches(problem.span)
                && let Some(job) = self.jobs.iter().find(|job| job.id.span == first_occurrence)
            {
                return Err(self.duplicate_job(job, problem.span));
            }
        }
        let Some(reference) = self
            .references
            .iter()
            .find(|reference| touches(reference.span))
        else {
            return Ok(None);
        };
        let Some(job) = job_named(self.workflow, &reference.id) else {
            return Err(refusal(
                format!("no job in this workflow has the ID \"{}\"", reference.id),
                "choose a job ID under jobs or a reference to an existing job".to_owned(),
            ));
        };
        Ok(Some((
            job,
            self.written_id(job, reference.text_span, reference.span)?,
        )))
    }

    fn duplicate_job(&self, job: &Job, other: Span) -> RenameRefusal {
        refusal(
            format!(
                "the jobs on lines {} and {} both have the ID \"{}\"",
                self.snapshot.line_of(job.id.span),
                self.snapshot.line_of(other),
                job.id.value
            ),
            "give each job its own ID, then rename again".to_owned(),
        )
    }

    fn written_id(
        &self,
        job: &Job,
        text_span: Option<Span>,
        span: Span,
    ) -> Result<Span, RenameRefusal> {
        text_span
            .filter(|text_span| {
                self.snapshot
                    .source()
                    .slice(*text_span)
                    .is_some_and(|written| written.eq_ignore_ascii_case(&job.id.value))
            })
            .ok_or_else(|| self.not_written_as_plain_text(job, span))
    }

    fn not_written_as_plain_text(&self, job: &Job, span: Span) -> RenameRefusal {
        refusal(
            format!(
                "\"{}\" on line {} is written with YAML escapes or an alias",
                job.id.value,
                self.snapshot.line_of(span)
            ),
            "write the ID as plain text".to_owned(),
        )
    }

    fn spans_to_rename(&self, job: &Job, new_id: Option<&str>) -> Result<Vec<Span>, RenameRefusal> {
        let id = &job.id.value;
        for problem in &self.snapshot.document().problems().lowering_problems {
            if let LoweringProblemKind::DuplicateKey {
                first_occurrence, ..
            } = problem.kind
                && first_occurrence == job.id.span
            {
                return Err(self.duplicate_job(job, problem.span));
            }
        }
        self.check_expressions(job, new_id)?;
        self.check_anchored_text(job)?;
        let references = self
            .references
            .iter()
            .filter(|reference| reference.id.eq_ignore_ascii_case(id))
            .map(|reference| (reference.text_span, reference.span));
        let spans = std::iter::once((job.id.text_span, job.id.span))
            .chain(references)
            .map(|(text_span, span)| self.written_id(job, text_span, span))
            .collect::<Result<BTreeSet<Span>, _>>()?;
        Ok(spans.into_iter().collect())
    }

    fn check_expressions(&self, job: &Job, new_id: Option<&str>) -> Result<(), RenameRefusal> {
        let id = &job.id.value;
        let by_hand = || format!("rename \"{id}\" by hand where you know every reader");
        for occurrence in self.expressions {
            let embedded = occurrence.expression;
            let line = |span| self.snapshot.line_of(span);
            if !embedded.syntax_errors.is_empty()
                && embedded
                    .text
                    .to_ascii_lowercase()
                    .contains(&id.to_ascii_lowercase())
            {
                return Err(refusal(
                    format!(
                        "the expression on line {} has syntax errors",
                        line(embedded.delimited_span)
                    ),
                    "fix it, then rename again".to_owned(),
                ));
            }
            for compared_id in std::iter::once(id.as_str()).chain(new_id) {
                if job_of(occurrence.owner).is_some_and(|owner| owner.id.span == job.id.span)
                    && embedded
                        .expression
                        .self_and_descendants_in_preorder()
                        .any(|expression| compares_the_running_job_with(expression, compared_id))
                {
                    return Err(refusal(
                        format!(
                            "the expression on line {} compares github.job with \"{compared_id}\"",
                            line(embedded.delimited_span)
                        ),
                        by_hand(),
                    ));
                }
            }
            for read in context_reads(occurrence) {
                match read {
                    ContextRead::ComputedKey { context, span }
                        if context.contains(occurrence.owner, id) =>
                    {
                        return Err(refusal(
                            format!(
                                "the expression on line {} reads {} with a computed key",
                                line(span),
                                context.name()
                            ),
                            format!("read each job by its ID, as in {}.{id}", context.name()),
                        ));
                    }
                    ContextRead::WholeContext { context, span }
                        if context.contains(occurrence.owner, id) =>
                    {
                        return Err(refusal(
                            format!(
                                "the expression on line {} reads the whole {} context, which has \"{id}\" as a key",
                                line(span),
                                context.name()
                            ),
                            by_hand(),
                        ));
                    }
                    ContextRead::JobNamed {
                        context: JobContext::Needs,
                        id: read_id,
                        span,
                    } if new_id.is_some_and(|name| read_id.eq_ignore_ascii_case(name))
                        && JobContext::Needs.contains(occurrence.owner, id)
                        && !JobContext::Needs.contains(occurrence.owner, &read_id) =>
                    {
                        return Err(refusal(
                            format!(
                                "renaming \"{id}\" to \"{read_id}\" would make needs.{read_id} on line {} start reading this job",
                                line(span.unwrap_or(embedded.delimited_span))
                            ),
                            "fix that reference or choose another ID".to_owned(),
                        ));
                    }
                    ContextRead::JobNamed {
                        context,
                        id: read_id,
                        span: None,
                    } if read_id.eq_ignore_ascii_case(id)
                        && context.contains(occurrence.owner, id) =>
                    {
                        return Err(self.not_written_as_plain_text(job, embedded.delimited_span));
                    }
                    ContextRead::JobNamed { .. }
                    | ContextRead::ComputedKey { .. }
                    | ContextRead::WholeContext { .. } => {}
                }
            }
        }
        Ok(())
    }

    /// An alias repeats the text of its anchor. The rename edits that text only where every
    /// repetition is this job ID.
    fn check_anchored_text(&self, job: &Job) -> Result<(), RenameRefusal> {
        let id = &job.id.value;
        let scalars: Vec<Span> = std::iter::once(job.id.span)
            .chain(
                self.jobs
                    .iter()
                    .flat_map(needed_ids)
                    .filter(|needed| needed.value.eq_ignore_ascii_case(id))
                    .map(|needed| needed.span),
            )
            .collect();
        for scalar in &scalars {
            let repetitions = self
                .workflow
                .alias_uses
                .iter()
                .filter(|alias_use| alias_use.anchored_node.contains_span(*scalar))
                .count();
            let job_ids = scalars.iter().filter(|other| *other == scalar).count();
            if repetitions > 0 && job_ids != repetitions + 1 {
                return Err(refusal(
                    format!(
                        "a YAML alias repeats \"{id}\" of line {} as something other than this job ID",
                        self.snapshot.line_of(*scalar)
                    ),
                    "write the text out in place of the alias, then rename again".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn check_new_id(&self, job: &Job, new_id: &str) -> Result<(), RenameRefusal> {
        if let Some(wording) = invalid_job_id_wording(new_id) {
            return Err(wording.into());
        }
        if WORDS_THAT_YAML_READS_AS_NULL_OR_A_BOOLEAN
            .iter()
            .any(|word| word.eq_ignore_ascii_case(new_id))
        {
            return Err(refusal(
                format!("YAML reads \"{new_id}\" as null or a boolean, and a job ID is text"),
                "choose another ID".to_owned(),
            ));
        }
        if new_id.eq_ignore_ascii_case(&job.id.value) {
            return Ok(());
        }
        let declared = self
            .jobs
            .iter()
            .find(|other| other.id.value.eq_ignore_ascii_case(new_id));
        if let Some(other) = declared {
            return Err(refusal(
                format!(
                    "the job on line {} already has the ID \"{}\"",
                    self.snapshot.line_of(other.id.span),
                    other.id.value
                ),
                "choose an unused job ID".to_owned(),
            ));
        }
        let read = self
            .references
            .iter()
            .find(|reference| reference.id.eq_ignore_ascii_case(new_id));
        if let Some(JobReference { id, span, .. }) = read {
            return Err(refusal(
                format!(
                    "line {} already refers to a job \"{id}\" that does not exist",
                    self.snapshot.line_of(*span)
                ),
                "fix that reference or choose another ID".to_owned(),
            ));
        }
        Ok(())
    }
}
