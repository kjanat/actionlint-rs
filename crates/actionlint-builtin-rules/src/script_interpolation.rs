use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::rc::Rc;

use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::runner_values::is_truthy;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_github_actions_expressions::taint::tainted_values_in_rendered_text;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::DocumentId;
use actionlint_project_model::ReadingsByKey;
use actionlint_project_model::StepSite;
use actionlint_project_model::step_shells::PossibleStepShell;
use actionlint_project_model::step_shells::ScriptShell;
use actionlint_project_model::step_shells::ShellDialect;
use actionlint_project_model::step_shells::posix_shell_invocation;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression as ExpressionSubject;
use actionlint_rule_analysis::subjects::ExpressionSettings;
use actionlint_run_script_reading::QuotingAroundTemplate;
use actionlint_run_script_reading::TemplateInShellScript;
use actionlint_run_script_reading::TemplatePlaceInShellScript;
use actionlint_run_script_reading::read_template_places_in_shell_script;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::EnvironmentVariables;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::MappingKey;
use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::RunScriptStep;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::TextWithSourceMap;
use actionlint_workflow_documents::model_queries::MatrixDomains;
use actionlint_workflow_documents::model_queries::MatrixKeyPresence;
use actionlint_workflow_documents::model_queries::MatrixKeyValues;
use actionlint_workflow_documents::model_queries::RunnerPlatform;

use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;
use crate::run_script_source_span::source_span_of_run_script_bytes;
use crate::script_injection::ScriptPlacement;
use crate::script_injection::script_placement;
use crate::script_value_outcomes::CallerSuppliedValues;
use crate::script_value_outcomes::every_outcome_is_written_in_the_file;

pub struct ScriptInterpolation;

pub const VALUE_MAY_CHANGE_SCRIPT_SYNTAX: RuleCode =
    RuleCode::new("unknown-script-value", Severity::Warning);

pub const SCALAR_PASTED_INTO_SCRIPT_TEXT: RuleCode =
    RuleCode::new("scalar-pasted-into-script-text", Severity::Warning);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Insertion {
    UnknownLanguage,
    ShellWord,
    DataArgument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ValueProof {
    Unsafe,
    DataArgumentOnly,
    LiteralWord,
}

impl ValueProof {
    fn of_text(text: &str) -> Self {
        if is_safe_script_word(text) {
            Self::LiteralWord
        } else if is_safe_data_argument_text(text) {
            Self::DataArgumentOnly
        } else {
            Self::Unsafe
        }
    }

    fn holds_at(self, insertion: Insertion) -> bool {
        match self {
            Self::LiteralWord => true,
            Self::DataArgumentOnly => insertion == Insertion::DataArgument,
            Self::Unsafe => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Safe,
    MayChangeSyntax,
    ScalarPastedIntoScriptText,
}

const SHELL_KEYWORDS: [&str; 17] = [
    "case", "coproc", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
    "select", "then", "time", "until", "while",
];

const REFERENCES_SAFE_ONLY_IN_A_DATA_ARGUMENT: [&str; 8] = [
    "github.repository_owner",
    "github.sha",
    "github.run_id",
    "github.run_number",
    "github.run_attempt",
    "github.repository_id",
    "github.repository_owner_id",
    "github.actor_id",
];

const ALWAYS_SAFE_REFERENCES: [&str; 9] = [
    "github.repository",
    "github.repositoryurl",
    "github.event_name",
    "github.ref_type",
    "github.repository_visibility",
    "runner.os",
    "runner.arch",
    "runner.environment",
    "job.status",
];

impl Rule for ScriptInterpolation {
    type Subject = ExpressionSubject;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "script-interpolation",
        "Report template values that the runner pastes into script text where they may change its syntax, also inside quotes, because the runner substitutes the value before the shell reads the quotes",
        &[
            &VALUE_MAY_CHANGE_SCRIPT_SYNTAX,
            &SCALAR_PASTED_INTO_SCRIPT_TEXT,
        ],
    )
    .disabled_until_the_configuration_enables_it();

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, ExpressionSubject>,
        report: &mut Reporter,
    ) {
        if script_placement(subject) != ScriptPlacement::ScriptText {
            return;
        }
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        let expression = &subject.expression.expression;
        if invalidates_expression(analysis)
            || !tainted_values_in_rendered_text(expression).is_empty()
        {
            return;
        }
        if every_outcome_is_written_in_the_file(expression) {
            return;
        }
        let readings = ReadingsSharedByExpressions::of(context);
        if let ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::CompositeAction { manifest },
            ..
        }) = subject.owner
            && readings
                .caller_supplied_values(subject.document.id(), manifest)
                .every_outcome_comes_from_the_file_or_the_caller(manifest, expression)
        {
            return;
        }
        let environment = StepEnvironment::of(subject, context, &readings);
        let mut judge = Judge {
            analysis,
            insertion: Insertion::UnknownLanguage,
            environment: &environment,
            matrix: matrix_proofs_of_the_job(subject, context, &readings),
        };
        let span = source_span(subject.expression, expression.span);
        let reader = ReaderOfTheScriptText::of(subject, context);
        let written = quoted_part_of(subject.expression, expression.span);
        for dialect in shell_script_dialects(subject, context) {
            judge.insertion = dialect.map_or(Insertion::UnknownLanguage, |_| Insertion::ShellWord);
            let mut verdict = judge.verdict(expression, &analysis.value_type);
            if verdict != Verdict::Safe
                && let Some(dialect) = dialect
                && stands_in_a_data_argument(subject, &readings, dialect)
            {
                judge.insertion = Insertion::DataArgument;
                verdict = judge.verdict(expression, &analysis.value_type);
            }
            match verdict {
                Verdict::Safe => {}
                Verdict::MayChangeSyntax => report.report(
                    &VALUE_MAY_CHANGE_SCRIPT_SYNTAX,
                    span,
                    DiagnosticWording::stating(reader.how_a_value_runs_as_code(&written))
                        .with_help(reader.how_to_pass_a_value_as_data()),
                ),
                Verdict::ScalarPastedIntoScriptText => report.report(
                    &SCALAR_PASTED_INTO_SCRIPT_TEXT,
                    span,
                    DiagnosticWording::stating(match reader {
                        ReaderOfTheScriptText::BashOrSh(QuotingAroundTemplate::Unquoted) => format!(
                            "{written} is not quoted, so the shell can read it as a command name or, before < or >, as a file descriptor"
                        ),
                        ReaderOfTheScriptText::BashOrSh(_)
                        | ReaderOfTheScriptText::JavaScript
                        | ReaderOfTheScriptText::PowerShell
                        | ReaderOfTheScriptText::AnotherShell => format!(
                            "GitHub inserts {written} into the script, where it can run as code"
                        ),
                    })
                    .with_help(reader.how_to_pass_a_value_as_data()),
                ),
            }
        }
    }
}

/// Go checks interpolation only for an expression without validation errors, and an unreferenced
/// format argument is a separate lint there.
///
/// - [`semantics.go`, line 212][can-check-interpolation]
///
/// [can-check-interpolation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/semantics.go#L212
fn invalidates_expression(analysis: &ExpressionAnalysis) -> bool {
    analysis.problems.iter().any(|problem| {
        !matches!(
            problem.kind,
            ExpressionProblemKind::FormatArgumentNotReferenced { .. }
        )
    })
}

/// One entry for each language that can read the script text, and `None` for a language other than
/// bash and sh.
fn shell_script_dialects(
    subject: &ExpressionOccurrence<'_>,
    context: &RuleContext<'_, ExpressionSubject>,
) -> Vec<Option<ShellDialect>> {
    let ExpressionSettings::InsideStep(settings) = context.inherited() else {
        return vec![None];
    };
    let ExpressionOwner::Step(site) = subject.owner else {
        return vec![None];
    };
    let StepExecution::RunScript(_) = &site.step.execution else {
        return vec![None];
    };
    let mut dialects = Vec::new();
    for shell in &settings.possible_shells {
        let dialect = match posix_shell_invocation(shell) {
            ScriptShell::ReadsRunBlockAsScriptFile { dialect, .. } => Some(dialect),
            ScriptShell::StopsBeforeTheScript | ScriptShell::Unchecked(_) => None,
        };
        if !dialects.contains(&dialect) {
            dialects.push(dialect);
        }
    }
    dialects
}

/// What the expressions of one action, step or job need alike.
struct ReadingsSharedByExpressions {
    caller_supplied_values: ReadingsByKey<DocumentId, CallerSuppliedValues>,
    templates_of_scripts: ReadingsByKey<ScriptInDialect, TemplatesOfOneScript>,
    literal_values: ReadingsByKey<EnvironmentOfOneStep, LiteralValuesByName>,
    matrix_proofs: ReadingsByKey<MatrixOfOneJob, MatrixProofs>,
}

impl ReadingsSharedByExpressions {
    /// Every expression of a project gets the same readings.
    fn of(context: &RuleContext<'_, ExpressionSubject>) -> Rc<Self> {
        context.shared_reading((), || Self {
            caller_supplied_values: ReadingsByKey::default(),
            templates_of_scripts: ReadingsByKey::default(),
            literal_values: ReadingsByKey::default(),
            matrix_proofs: ReadingsByKey::default(),
        })
    }

    fn caller_supplied_values(
        &self,
        document: DocumentId,
        manifest: &ActionManifest,
    ) -> Rc<CallerSuppliedValues> {
        self.caller_supplied_values
            .get_or_read(document, || CallerSuppliedValues::of(manifest))
    }

    fn templates_of_a_script(
        &self,
        document: DocumentId,
        step: &Step,
        run: &RunScriptStep,
        script: &TextWithSourceMap,
        dialect: ShellDialect,
    ) -> Rc<TemplatesOfOneScript> {
        let in_dialect = ScriptInDialect {
            document,
            step: step.span,
            dialect,
        };
        self.templates_of_scripts.get_or_read(in_dialect, || {
            TemplatesOfOneScript::of(step, run, script, dialect)
        })
    }

    fn literal_environment_of_step(
        &self,
        document: DocumentId,
        step: &Step,
        comparison: NameComparison,
    ) -> Rc<LiteralValuesByName> {
        let of_the_step = EnvironmentOfOneStep {
            document,
            step: step.span,
            comparison,
        };
        self.literal_values.get_or_read(of_the_step, || {
            LiteralValuesByName::of(step.environment_variables(), comparison)
        })
    }

    fn matrix_proofs(
        &self,
        document: DocumentId,
        job: &Job,
        domains: &MatrixDomains<'_>,
    ) -> Rc<MatrixProofs> {
        let of_the_job = MatrixOfOneJob {
            document,
            job_id: job.id.span,
        };
        self.matrix_proofs
            .get_or_read(of_the_job, || matrix_proofs(domains))
    }
}

/// The script of one step that a shell with this dialect reads.
#[derive(PartialEq, Eq, Hash)]
struct ScriptInDialect {
    document: DocumentId,
    step: Span,
    dialect: ShellDialect,
}

struct TemplatesOfOneScript(HashMap<ByteOffset, TemplateInShellScript>);

impl TemplatesOfOneScript {
    fn of(
        step: &Step,
        run: &RunScriptStep,
        script: &TextWithSourceMap,
        dialect: ShellDialect,
    ) -> Self {
        Self(
            read_template_places_in_shell_script(&script.text, dialect)
                .into_iter()
                .map(|template| {
                    let range = template.template_byte_range.clone();
                    let span = source_span_of_run_script_bytes(step, run, script, range);
                    (span.start(), template)
                })
                .collect(),
        )
    }
}

fn template_in_the_script(
    subject: &ExpressionOccurrence<'_>,
    readings: &ReadingsSharedByExpressions,
    dialect: ShellDialect,
) -> Option<TemplateInShellScript> {
    let ExpressionOwner::Step(site) = subject.owner else {
        return None;
    };
    let StepExecution::RunScript(run) = &site.step.execution else {
        return None;
    };
    let Some(script) = &run.script_text else {
        return None;
    };
    readings
        .templates_of_a_script(subject.document.id(), site.step, run, script, dialect)
        .0
        .get(&subject.expression.delimited_span.start())
        .cloned()
}

fn stands_in_a_data_argument(
    subject: &ExpressionOccurrence<'_>,
    readings: &ReadingsSharedByExpressions,
    dialect: ShellDialect,
) -> bool {
    template_in_the_script(subject, readings, dialect).is_some_and(|template| {
        template.place != TemplatePlaceInShellScript::OutsideEveryKnownDataArgument
    })
}

/// What reads the script text that an expression becomes part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReaderOfTheScriptText {
    BashOrSh(QuotingAroundTemplate),
    JavaScript,
    PowerShell,
    AnotherShell,
}

impl ReaderOfTheScriptText {
    /// Several shells can run one step. Then only what holds for each of them is known.
    pub(crate) fn of(
        subject: &ExpressionOccurrence<'_>,
        context: &RuleContext<'_, ExpressionSubject>,
    ) -> Self {
        if let ExpressionOwner::Step(site) = subject.owner
            && let StepExecution::UsesAction(_) = &site.step.execution
        {
            return Self::JavaScript;
        }
        if runs_in_powershell_alone(context) {
            return Self::PowerShell;
        }
        let readings = ReadingsSharedByExpressions::of(context);
        let mut quoting = shell_script_dialects(subject, context)
            .into_iter()
            .map(|dialect| {
                template_in_the_script(subject, &readings, dialect?)
                    .map(|template| template.quoting)
            });
        match quoting.next().flatten() {
            Some(first) if quoting.all(|other| other == Some(first)) => Self::BashOrSh(first),
            _ => Self::AnotherShell,
        }
    }

    /// How a value can end the place it stands in and run as code.
    pub(crate) fn how_a_value_runs_as_code(self, value: &str) -> String {
        match self {
            Self::BashOrSh(QuotingAroundTemplate::DoubleQuotes) => format!(
                "A double quote in {value} can end the quoted string, and the text after it can run as shell commands"
            ),
            Self::BashOrSh(QuotingAroundTemplate::SingleQuotes) => format!(
                "A single quote in {value} can end the quoted string, and the text after it can run as shell commands"
            ),
            Self::BashOrSh(QuotingAroundTemplate::Unquoted) => format!(
                "{value} is not quoted in the shell script, so a semicolon in it can start another command"
            ),
            Self::BashOrSh(QuotingAroundTemplate::Other) => {
                format!("GitHub inserts {value} into the shell script, where it can run as code")
            }
            Self::JavaScript => {
                format!("GitHub inserts {value} into the JavaScript, where it can run as code")
            }
            Self::PowerShell => format!(
                "GitHub inserts {value} into the PowerShell script, where it can run as code"
            ),
            Self::AnotherShell => {
                format!("GitHub inserts {value} into the script, where it can run as code")
            }
        }
    }

    pub(crate) fn how_to_pass_a_value_as_data(self) -> &'static str {
        match self {
            Self::BashOrSh(_) => {
                "Assign the value to an env variable and use \"$NAME\" in the script"
            }
            Self::JavaScript => {
                "Assign the value to an env variable and use process.env.NAME in the script"
            }
            Self::PowerShell => {
                "Assign the value to an env variable and use $env:NAME in the script"
            }
            Self::AnotherShell => {
                "Assign the value to an env variable and read that variable in the script"
            }
        }
    }
}

fn runs_in_powershell_alone(context: &RuleContext<'_, ExpressionSubject>) -> bool {
    let ExpressionSettings::InsideStep(settings) = context.inherited() else {
        return false;
    };
    !settings.possible_shells.is_empty()
        && settings.possible_shells.iter().all(|shell| match shell {
            PossibleStepShell::Command(command) => {
                let program = command.text.split(' ').next().unwrap_or_default();
                ["pwsh", "powershell"]
                    .iter()
                    .any(|name| program.eq_ignore_ascii_case(name))
            }
            PossibleStepShell::Unknown(_) => false,
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum NameComparison {
    Exact,
    IgnoringCase,
}

impl NameComparison {
    fn key_of(self, name: &str) -> String {
        match self {
            Self::Exact => name.to_owned(),
            Self::IgnoringCase => name.to_ascii_lowercase(),
        }
    }
}

#[derive(PartialEq, Eq, Hash)]
struct EnvironmentOfOneStep {
    document: DocumentId,
    step: Span,
    comparison: NameComparison,
}

struct StepEnvironment {
    literal_values: Rc<LiteralValuesByName>,
    comparison: NameComparison,
}

/// The last literal value of each variable.
#[derive(Default)]
struct LiteralValuesByName(HashMap<String, String>);

impl StepEnvironment {
    /// Go reads only the step's own `env:` block.
    ///
    /// - [`workflow.go`, line 232][step-env]
    ///
    /// [step-env]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/workflow.go#L232
    fn of(
        subject: &ExpressionOccurrence<'_>,
        context: &RuleContext<'_, ExpressionSubject>,
        readings: &ReadingsSharedByExpressions,
    ) -> Self {
        let comparison = match context.inherited() {
            ExpressionSettings::InsideStep(settings)
                if settings.runner.platform == RunnerPlatform::Windows =>
            {
                NameComparison::IgnoringCase
            }
            ExpressionSettings::InsideStep(_) | ExpressionSettings::OutsideSteps => {
                NameComparison::Exact
            }
        };
        let literal_values = match subject.owner {
            ExpressionOwner::Step(site) => {
                readings.literal_environment_of_step(subject.document.id(), site.step, comparison)
            }
            ExpressionOwner::Workflow { .. }
            | ExpressionOwner::Job { .. }
            | ExpressionOwner::ActionManifest { .. } => Rc::default(),
        };
        Self {
            literal_values,
            comparison,
        }
    }

    fn literal_value(&self, name: &str) -> Option<&str> {
        self.literal_values
            .0
            .get(&self.comparison.key_of(name))
            .map(String::as_str)
    }
}

impl LiteralValuesByName {
    fn of(block: Option<&Templated<EnvironmentVariables>>, comparison: NameComparison) -> Self {
        let Some(Templated::Literal(mapping)) = block else {
            return Self::default();
        };
        Self(
            mapping
                .value
                .entries
                .iter()
                .filter_map(|entry| match entry {
                    TemplatedMappingEntry::Named { name, value } => {
                        Some((comparison.key_of(&name.value), value.literal()?.clone()))
                    }
                    TemplatedMappingEntry::ComputedName { .. }
                    | TemplatedMappingEntry::Inserted { .. } => None,
                })
                .collect(),
        )
    }
}

type MatrixProofs = Option<BTreeMap<String, ValueProof>>;

#[derive(PartialEq, Eq, Hash)]
struct MatrixOfOneJob {
    document: DocumentId,
    job_id: Span,
}

fn matrix_proofs_of_the_job<'project>(
    subject: &ExpressionOccurrence<'project>,
    context: &RuleContext<'project, ExpressionSubject>,
    readings: &ReadingsSharedByExpressions,
) -> Rc<MatrixProofs> {
    let ExpressionOwner::Step(StepSite {
        owner: StepSequenceOwner::Job { job, .. },
        ..
    }) = subject.owner
    else {
        return Rc::default();
    };
    readings.matrix_proofs(subject.document.id(), job, &context.matrix_domains_of(job))
}

/// The proofs follow `safeMatrixScriptReferences`.
///
/// - [`script_values.go`, line 103][safe-matrix-script-references]
///
/// [safe-matrix-script-references]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/script_values.go#L103
fn matrix_proofs(domains: &MatrixDomains<'_>) -> MatrixProofs {
    let MatrixDomains::Keys(keys) = domains else {
        return None;
    };
    let mut result = BTreeMap::new();
    for key in keys.iter().filter(|key| is_script_path_name(&key.name)) {
        let MatrixKeyValues::Enumerated(values) = &key.values else {
            return None;
        };
        let mut paths: BTreeMap<String, ValueProof> = BTreeMap::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for value in values {
            let mut current = BTreeMap::new();
            value_paths(
                &format!("matrix.{}", key.name),
                &KnownValue::of_raw(value)?,
                &mut current,
            )?;
            for (path, proof) in current {
                paths
                    .entry(path.clone())
                    .and_modify(|existing| *existing = (*existing).min(proof))
                    .or_insert(proof);
                *counts.entry(path).or_default() += 1;
            }
        }
        for (path, proof) in paths {
            let in_every_value = counts.get(&path) == Some(&values.len());
            let proof = if in_every_value && key.presence == MatrixKeyPresence::InEveryCombination {
                proof
            } else {
                proof.min(ValueProof::DataArgumentOnly)
            };
            if proof != ValueProof::Unsafe {
                result.insert(path, proof);
            }
        }
    }
    Some(result)
}

enum KnownValue {
    Text(String),
    Scalar,
    Object(Vec<(String, KnownValue)>),
    Array(Vec<KnownValue>),
}

impl KnownValue {
    fn of_raw(value: &RawValue) -> Option<Self> {
        match &value.kind {
            RawValueKind::Scalar(ScalarValue::String(text)) => Some(Self::Text(text.clone())),
            RawValueKind::Scalar(
                ScalarValue::Number(_) | ScalarValue::Boolean(_) | ScalarValue::Null,
            ) => Some(Self::Scalar),
            RawValueKind::Mapping(entries) => entries
                .iter()
                .map(|entry| match &entry.key {
                    MappingKey::Literal(name) => {
                        Some((name.value.clone(), Self::of_raw(&entry.value)?))
                    }
                    MappingKey::InsertDirective { .. } | MappingKey::Computed(_) => None,
                })
                .collect::<Option<_>>()
                .map(Self::Object),
            RawValueKind::Sequence(items) => items
                .iter()
                .map(Self::of_raw)
                .collect::<Option<_>>()
                .map(Self::Array),
            // Go evaluates a matrix value written as a constant expression.
            //
            // - [`resolution.go`, line 248][matrix-expression]
            //
            // [matrix-expression]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/matrix/resolution.go#L248
            RawValueKind::SingleExpression(expression) => {
                match evaluate_constant(&expression.expression) {
                    ConstantValue::Known(value) => Some(Self::of_json(&value)),
                    ConstantValue::DependsOnRuntime => None,
                }
            }
            RawValueKind::Interpolated(_) | RawValueKind::Unavailable => None,
        }
    }

    fn of_json(value: &RunnerExpressionValue) -> Self {
        match value {
            RunnerExpressionValue::String(text) => Self::Text(text.clone()),
            RunnerExpressionValue::Null
            | RunnerExpressionValue::Boolean(_)
            | RunnerExpressionValue::Number(_) => Self::Scalar,
            RunnerExpressionValue::Object(members) => Self::Object(
                members
                    .iter()
                    .map(|(name, member)| (name.clone(), Self::of_json(member)))
                    .collect(),
            ),
            RunnerExpressionValue::Array(items) => {
                Self::Array(items.iter().map(Self::of_json).collect())
            }
        }
    }
}

fn value_paths(
    path: &str,
    value: &KnownValue,
    proofs: &mut BTreeMap<String, ValueProof>,
) -> Option<()> {
    match value {
        KnownValue::Text(text) => {
            proofs.insert(path.to_owned(), ValueProof::of_text(text));
        }
        KnownValue::Scalar => {
            proofs.insert(path.to_owned(), ValueProof::DataArgumentOnly);
        }
        KnownValue::Object(members) => {
            proofs.insert(path.to_owned(), ValueProof::Unsafe);
            let mut every_member = ValueProof::LiteralWord;
            let mut names: HashSet<String> = HashSet::new();
            for (name, member_value) in members {
                let lowercase = name.to_ascii_lowercase();
                if !names.insert(lowercase.clone()) {
                    return None;
                }
                let mut member = BTreeMap::new();
                value_paths("", member_value, &mut member)?;
                every_member =
                    every_member.min(member.get("").copied().unwrap_or(ValueProof::Unsafe));
                if is_script_path_name(name) {
                    for (suffix, proof) in member {
                        proofs.insert(format!("{path}.{lowercase}{suffix}"), proof);
                    }
                }
            }
            proofs.insert(
                any_member_path(path),
                every_member.min(ValueProof::DataArgumentOnly),
            );
        }
        KnownValue::Array(items) => {
            proofs.insert(path.to_owned(), ValueProof::Unsafe);
            let mut every_item = ValueProof::LiteralWord;
            for (index, item) in items.iter().enumerate() {
                let item_path = format!("{path}[{index}]");
                value_paths(&item_path, item, proofs)?;
                every_item = every_item.min(
                    proofs
                        .get(&item_path)
                        .copied()
                        .unwrap_or(ValueProof::Unsafe),
                );
            }
            proofs.insert(
                any_member_path(path),
                every_item.min(ValueProof::DataArgumentOnly),
            );
        }
    }
    Some(())
}

/// A selector the file does not fix can pick any member, or none, and a missing member reads as an
/// empty string.
fn any_member_path(path: &str) -> String {
    format!("{path}[*]")
}

fn is_script_path_name(name: &str) -> bool {
    !name.is_empty()
        && name.char_indices().all(|(index, character)| {
            character == '_'
                || character.is_ascii_alphabetic()
                || index > 0 && character.is_ascii_digit()
        })
}

fn function_name(expression: &Expression) -> Option<(String, &[Expression])> {
    let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &expression.without_enclosing_parentheses().kind
    else {
        return None;
    };
    Some((function.case_insensitive_name(), arguments))
}

fn string_literal(expression: &Expression) -> Option<&str> {
    let ExpressionKind::StringLiteral(text) = &expression.without_enclosing_parentheses().kind
    else {
        return None;
    };
    Some(text)
}

pub(crate) fn reference_path(expression: &Expression) -> Option<String> {
    match &expression.without_enclosing_parentheses().kind {
        ExpressionKind::ContextAccess(context) => Some(context.case_insensitive_name()),
        ExpressionKind::PropertyDereference { receiver, property } => Some(format!(
            "{}.{}",
            reference_path(receiver)?,
            property.case_insensitive_name()
        )),
        ExpressionKind::IndexAccess { operand, index } => Some(format!(
            "{}.{}",
            reference_path(operand)?,
            string_literal(index)?.to_ascii_lowercase()
        )),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn selected_property(expression: &Expression) -> Option<(&Expression, &str)> {
    match &expression.without_enclosing_parentheses().kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            Some((receiver, property.spelling.as_str()))
        }
        ExpressionKind::IndexAccess { operand, index } => Some((operand, string_literal(index)?)),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn context_name(expression: &Expression) -> Option<String> {
    let ExpressionKind::ContextAccess(context) = &expression.without_enclosing_parentheses().kind
    else {
        return None;
    };
    Some(context.case_insensitive_name())
}

fn environment_variable_name(expression: &Expression) -> Option<&str> {
    let (receiver, name) = selected_property(expression)?;
    (context_name(receiver).as_deref() == Some("env")).then_some(name)
}

fn matrix_reference_path(expression: &Expression) -> Option<String> {
    match &expression.without_enclosing_parentheses().kind {
        ExpressionKind::ContextAccess(context) => {
            (context.case_insensitive_name() == "matrix").then(|| "matrix".to_owned())
        }
        ExpressionKind::PropertyDereference { receiver, property } => {
            if !is_script_path_name(&property.spelling) {
                return None;
            }
            Some(format!(
                "{}.{}",
                matrix_reference_path(receiver)?,
                property.case_insensitive_name()
            ))
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let base = matrix_reference_path(operand)?;
            if let ExpressionKind::IntegerLiteral(position) =
                &index.without_enclosing_parentheses().kind
            {
                return Some(format!("{base}[{position}]"));
            }
            let key = string_literal(index).filter(|key| is_script_path_name(key))?;
            Some(format!("{base}.{}", key.to_ascii_lowercase()))
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

#[derive(Clone, Copy)]
enum Operand<'expression> {
    Whole(&'expression Expression),
    ChainPrefix {
        operator: LogicalOperator,
        operands: &'expression [Expression],
    },
}

impl<'expression> Operand<'expression> {
    fn of(expression: &'expression Expression) -> Self {
        let expression = expression.without_enclosing_parentheses();
        if let ExpressionKind::LogicalChain { operator, operands } = &expression.kind
            && operands.len() > 1
        {
            return Self::ChainPrefix {
                operator: *operator,
                operands,
            };
        }
        Self::Whole(expression)
    }

    fn split(self) -> Option<(LogicalOperator, Self, &'expression Expression)> {
        let Self::ChainPrefix { operator, operands } = self else {
            return None;
        };
        let (last, earlier) = operands.split_last()?;
        let left = match earlier {
            [single] => Self::of(single),
            several => Self::ChainPrefix {
                operator,
                operands: several,
            },
        };
        Some((operator, left, last))
    }

    /// `And` and `Or` return the deciding operand.
    ///
    /// - `&&`: [`And.cs`, line 41][and]
    /// - `||`: [`Or.cs`, line 41][or]
    ///
    /// [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41
    /// [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41
    fn constant(self) -> Option<RunnerExpressionValue> {
        match self {
            Self::Whole(expression) => match evaluate_constant(expression) {
                ConstantValue::Known(value) => Some(value),
                ConstantValue::DependsOnRuntime => None,
            },
            Self::ChainPrefix { operator, operands } => {
                let mut last = None;
                for operand in operands {
                    let ConstantValue::Known(value) = evaluate_constant(operand) else {
                        return None;
                    };
                    let decides = match operator {
                        LogicalOperator::And => !is_truthy(&value),
                        LogicalOperator::Or => is_truthy(&value),
                    };
                    if decides {
                        return Some(value);
                    }
                    last = Some(value);
                }
                last
            }
        }
    }
}

struct Judge<'judge> {
    analysis: &'judge ExpressionAnalysis,
    insertion: Insertion,
    environment: &'judge StepEnvironment,
    matrix: Rc<MatrixProofs>,
}

impl Judge<'_> {
    fn type_of(&self, expression: &Expression) -> Option<&ValueType> {
        self.analysis.type_of_subexpression(expression)
    }

    /// This follows `IsScalarInterpolation`.
    ///
    /// - [`script-interpolation.go`, line 35][is-scalar-interpolation]
    ///
    /// [is-scalar-interpolation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation.go#L35
    fn is_scalar_interpolation(&self, expression: &Expression) -> bool {
        let rendered = match function_name(expression) {
            Some((name, [argument])) if name == "tojson" => argument,
            _ => expression,
        };
        matches!(
            self.type_of(rendered),
            Some(ValueType::Boolean | ValueType::Number | ValueType::Null)
        )
    }

    fn in_data_argument(&self) -> bool {
        self.insertion == Insertion::DataArgument
    }

    fn scalar_verdict(&self) -> Verdict {
        if self.in_data_argument() {
            Verdict::Safe
        } else {
            Verdict::ScalarPastedIntoScriptText
        }
    }

    fn verdict(&self, expression: &Expression, value_type: &ValueType) -> Verdict {
        if *value_type == ValueType::String && self.is_scalar_interpolation(expression) {
            return self.scalar_verdict();
        }
        match value_type {
            ValueType::Object(_) | ValueType::Array(_) => return Verdict::Safe,
            ValueType::Boolean | ValueType::Number | ValueType::Null => {
                return self.scalar_verdict();
            }
            ValueType::Any | ValueType::String => {}
        }
        if self.insertion == Insertion::UnknownLanguage {
            return Verdict::MayChangeSyntax;
        }
        if self.is_safe(Operand::of(expression)) {
            Verdict::Safe
        } else {
            Verdict::MayChangeSyntax
        }
    }

    fn is_safe_reference(&self, expression: &Expression) -> bool {
        if self.is_scalar_interpolation(expression) {
            return self.in_data_argument();
        }
        if self.is_known_status_selector(expression) {
            return true;
        }
        if self.is_safe_matrix_reference(expression) {
            return true;
        }
        environment_variable_name(expression).is_some_and(|name| {
            self.environment
                .literal_value(name)
                .is_some_and(|text| ValueProof::of_text(text).holds_at(self.insertion))
        })
    }

    fn is_known_status_selector(&self, expression: &Expression) -> bool {
        let Some((receiver, _)) = selected_property(expression) else {
            return false;
        };
        let names_steps_or_needs =
            matches!(context_name(receiver).as_deref(), Some("steps" | "needs"));
        names_steps_or_needs && matches!(self.type_of(expression), Some(ValueType::Object(_)))
    }

    fn is_safe_matrix_reference(&self, expression: &Expression) -> bool {
        let Some(proofs) = self.matrix.as_ref() else {
            return false;
        };
        if let Some(proof) = matrix_reference_path(expression).and_then(|path| proofs.get(&path)) {
            return proof.holds_at(self.insertion);
        }
        if !self.in_data_argument() {
            return false;
        }
        let selected_from = match &expression.without_enclosing_parentheses().kind {
            ExpressionKind::IndexAccess { operand, .. } => operand,
            ExpressionKind::PropertyDereference { receiver, .. } => receiver,
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::FunctionCall { .. }
            | ExpressionKind::LogicalNot { .. }
            | ExpressionKind::Comparison { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => return false,
        };
        matrix_reference_path(selected_from)
            .and_then(|path| proofs.get(&any_member_path(&path)))
            .is_some_and(|proof| proof.holds_at(self.insertion))
    }

    /// This follows `safeScriptExpression`.
    ///
    /// - [`script-interpolation.go`, line 148][safe-script-expression]
    ///
    /// [safe-script-expression]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation.go#L148
    fn is_safe(&self, operand: Operand<'_>) -> bool {
        if let Some(value) = operand.constant() {
            return match value {
                RunnerExpressionValue::String(text) => {
                    ValueProof::of_text(&text).holds_at(self.insertion)
                }
                RunnerExpressionValue::Null
                | RunnerExpressionValue::Boolean(_)
                | RunnerExpressionValue::Number(_) => self.in_data_argument(),
                RunnerExpressionValue::Array(_) | RunnerExpressionValue::Object(_) => false,
            };
        }
        if let Some((operator, left, right)) = operand.split() {
            return self.is_safe_logical(operator, left, right);
        }
        let Operand::Whole(expression) = operand else {
            return false;
        };
        if self.is_safe_reference(expression) || self.is_safe_status_reference(expression) {
            return true;
        }
        match reference_path(expression) {
            Some(path) if ALWAYS_SAFE_REFERENCES.contains(&path.as_str()) => return true,
            Some(path) if REFERENCES_SAFE_ONLY_IN_A_DATA_ARGUMENT.contains(&path.as_str()) => {
                return self.in_data_argument();
            }
            Some(_) | None => {}
        }
        match &expression.kind {
            ExpressionKind::FunctionCall { .. } => self.is_safe_call(expression),
            ExpressionKind::Comparison { .. } | ExpressionKind::LogicalNot { .. } => {
                self.in_data_argument()
            }
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::PropertyDereference { .. }
            | ExpressionKind::IndexAccess { .. }
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => false,
        }
    }

    fn is_safe_logical(
        &self,
        operator: LogicalOperator,
        left: Operand<'_>,
        right: &Expression,
    ) -> bool {
        let right = Operand::of(right);
        if let Some(value) = left.constant() {
            return if is_truthy(&value) != (operator == LogicalOperator::Or) {
                self.is_safe(right)
            } else {
                self.is_safe(left)
            };
        }
        match operator {
            LogicalOperator::And => self.is_safe_when_falsy(left) && self.is_safe(right),
            LogicalOperator::Or => self.is_safe_when_truthy(left) && self.is_safe(right),
        }
    }

    fn is_safe_call(&self, expression: &Expression) -> bool {
        let Some((name, arguments)) = function_name(expression) else {
            return false;
        };
        match name.as_str() {
            "contains" | "startswith" | "endswith" | "hashfiles" => self.in_data_argument(),
            "case" if arguments.len() >= 3 && arguments.len() % 2 == 1 => {
                let Some((fallback, pairs)) = arguments.split_last() else {
                    return false;
                };
                for pair in pairs.chunks(2) {
                    let [predicate, branch] = pair else {
                        return false;
                    };
                    match Operand::of(predicate).constant() {
                        Some(value) if !is_truthy(&value) => continue,
                        Some(_) => return self.is_safe(Operand::of(branch)),
                        None => {
                            if !self.is_safe(Operand::of(branch)) {
                                return false;
                            }
                        }
                    }
                }
                self.is_safe(Operand::of(fallback))
            }
            _ => false,
        }
    }

    fn is_safe_when_truthy(&self, operand: Operand<'_>) -> bool {
        if let Some(value) = operand.constant() {
            return !is_truthy(&value) || self.is_safe(operand);
        }
        match operand.split() {
            Some((LogicalOperator::And, _, right)) => self.is_safe_when_truthy(Operand::of(right)),
            Some((LogicalOperator::Or, left, right)) => {
                self.is_safe_when_truthy(left) && self.is_safe_when_truthy(Operand::of(right))
            }
            None => self.is_safe(operand),
        }
    }

    fn is_safe_when_falsy(&self, operand: Operand<'_>) -> bool {
        if self.in_data_argument() {
            return true;
        }
        if let Some(value) = operand.constant() {
            return is_truthy(&value) || self.is_safe(operand);
        }
        match operand.split() {
            Some((LogicalOperator::And, left, right)) => {
                self.is_safe_when_falsy(left) && self.is_safe_when_falsy(Operand::of(right))
            }
            Some((LogicalOperator::Or, _, right)) => self.is_safe_when_falsy(Operand::of(right)),
            None => self.is_safe(operand),
        }
    }

    /// This follows `safeScriptStatusReference`.
    ///
    /// - [`script-interpolation.go`, line 271][safe-script-status-reference]
    ///
    /// [safe-script-status-reference]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/script-interpolation.go#L271
    fn is_safe_status_reference(&self, expression: &Expression) -> bool {
        let Some((receiver, property)) = selected_property(expression) else {
            return false;
        };
        let property = property.to_ascii_lowercase();
        let (context, static_selector) = match &receiver.without_enclosing_parentheses().kind {
            ExpressionKind::PropertyDereference { receiver, .. } => (receiver, true),
            ExpressionKind::IndexAccess { operand, index } => {
                (operand, string_literal(index).is_some())
            }
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::FunctionCall { .. }
            | ExpressionKind::LogicalNot { .. }
            | ExpressionKind::Comparison { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => return false,
        };
        let Some(context) = context_name(context) else {
            return false;
        };
        let status_property = match context.as_str() {
            "steps" => matches!(property.as_str(), "conclusion" | "outcome"),
            "needs" => property == "result",
            _ => false,
        };
        status_property
            && (self.in_data_argument() || static_selector && self.is_safe_reference(receiver))
    }
}

fn is_literal_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || "_./:-".contains(character)
}

fn is_data_argument_character(character: char) -> bool {
    is_literal_character(character) || "=+,@%^~*?[]".contains(character)
}

fn is_safe_data_argument_text(text: &str) -> bool {
    text.chars().all(is_data_argument_character)
}

fn is_safe_script_word(text: &str) -> bool {
    let io_number = !text.is_empty() && text.chars().all(|character| character.is_ascii_digit());
    !text.is_empty()
        && text.chars().all(is_literal_character)
        && !io_number
        && !SHELL_KEYWORDS.contains(&text)
}

#[cfg(test)]
mod tests {
    use actionlint_project_model::DocumentRole;
    use actionlint_project_model::Project;
    use actionlint_project_model::ProjectBuilder;
    use actionlint_project_model::step_sites_of;
    use actionlint_workflow_documents::model::DocumentKind;
    use actionlint_workflow_documents::model_queries::matrix_domains_of;

    use super::*;
    use crate::readings_of_each_occurrence::readings_of_each_occurrence;

    #[test]
    fn literal_words_exclude_keywords_io_numbers_and_shell_syntax() {
        for word in [
            "echo",
            "linux-x64",
            "org/repo",
            "fi-linux",
            "https://github.com/org/repo",
            "-2",
            "2.0",
            "2f",
        ] {
            assert!(is_safe_script_word(word), "{word}");
        }
        for word in SHELL_KEYWORDS.iter().copied().chain([
            "", "0", "123", "a b", "$x", "a;b", "*.txt", "a,b", "@args", "%NAME%", "a!b",
        ]) {
            assert!(!is_safe_script_word(word), "{word}");
        }
    }

    #[test]
    fn script_path_names_start_with_a_letter_or_underscore() {
        assert!(is_script_path_name("os_2"));
        assert!(is_script_path_name("_x"));
        assert!(!is_script_path_name("2os"));
        assert!(!is_script_path_name("node-version"));
        assert!(!is_script_path_name(""));
    }

    fn project_of(name: &str, text: &str, kind: DocumentKind, role: DocumentRole) -> Project {
        let mut builder = ProjectBuilder::new();
        builder.add_document(name, text, kind, role).unwrap();
        builder.build()
    }

    fn readings_that_every_expression_shares(project: &Project) -> Rc<ReadingsSharedByExpressions> {
        let of_each_expression =
            readings_of_each_occurrence(project, ReadingsSharedByExpressions::of);
        let [first, second] = of_each_expression.as_slice() else {
            panic!("{} expressions", of_each_expression.len());
        };
        similar_asserts::assert_eq!(actual: Rc::ptr_eq(first, second), expected: true);
        Rc::clone(first)
    }

    #[test]
    fn the_expressions_of_one_script_share_what_was_read_of_its_step_and_job() {
        let project = project_of(
            "ci.yml",
            include_str!("fixtures/two-expressions-in-one-script-workflow.yml"),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        );
        let site = step_sites_of(&project)[0];
        let document = site.document.id();
        let StepSequenceOwner::Job { job, .. } = site.owner else {
            panic!("no job");
        };
        let StepExecution::RunScript(run) = &site.step.execution else {
            panic!("no script");
        };
        let script = run.script_text.as_ref().unwrap();
        let readings = readings_that_every_expression_shares(&project);
        let of_each_expression = [(); 2].map(|()| {
            (
                readings.templates_of_a_script(
                    document,
                    site.step,
                    run,
                    script,
                    ShellDialect::Bash,
                ),
                readings.literal_environment_of_step(document, site.step, NameComparison::Exact),
                readings.matrix_proofs(document, job, &matrix_domains_of(job)),
            )
        });
        let [first, second] = &of_each_expression;
        similar_asserts::assert_eq!(
            actual: (
                first.0.0.len(),
                first.1.0.get("TARGET").map(String::as_str),
                first.2.as_ref().as_ref().map(BTreeMap::len),
            ),
            expected: (2, Some("release"), Some(1))
        );
        similar_asserts::assert_eq!(
            actual: [
                Rc::ptr_eq(&first.0, &second.0),
                Rc::ptr_eq(&first.1, &second.1),
                Rc::ptr_eq(&first.2, &second.2),
            ],
            expected: [true, true, true]
        );
    }

    #[test]
    fn the_expressions_of_one_action_share_what_its_callers_supply() {
        let project = project_of(
            "action.yml",
            include_str!("fixtures/two-expressions-in-one-script-action.yml"),
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        );
        let document = &project.documents()[0];
        let manifest = document.action_manifest().unwrap();
        let readings = readings_that_every_expression_shares(&project);
        let [first, second] =
            [(); 2].map(|()| readings.caller_supplied_values(document.id(), manifest));
        similar_asserts::assert_eq!(actual: Rc::ptr_eq(&first, &second), expected: true);
    }
}
