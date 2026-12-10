use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_rule_api::{
    ActionManifestFile, GithubRunEffect, ProposedEdit, ProposedFix, ReportedTextTag, Reporter,
    Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{ActionInput, ActionManifest, MappingPosition, UnknownKey};

pub struct MisspelledActionMetadataKey;

pub const KEY_ONE_EDIT_FROM_DOCUMENTED_KEY: RuleCode = RuleCode {
    name: "key-one-edit-from-documented-key",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for MisspelledActionMetadataKey {
    type Subject = ActionManifestFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "misspelled-action-metadata-key",
        description: "Report an extra action manifest or input key one edit away from a documented key it lacks",
        codes: &[&KEY_ONE_EDIT_FROM_DOCUMENTED_KEY],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ActionManifest,
        _context: &RuleContext<'project, ActionManifestFile>,
        report: &mut Reporter,
    ) {
        let documented = [
            ("name", subject.name.is_some()),
            ("author", subject.author.is_some()),
            ("description", subject.description.is_some()),
            ("inputs", subject.inputs.is_some()),
            ("outputs", subject.outputs.is_some()),
            ("runs", subject.runs.is_some()),
            ("branding", subject.branding.is_some()),
        ];
        let inputs = subject
            .inputs
            .iter()
            .flat_map(|section| &section.declarations);
        for key in &subject.unrecognized.unknown_keys {
            if key.position == MappingPosition::ActionManifestRoot {
                report_misspelling(report, key, &documented, KeyOwner::Manifest);
            } else if key.position == MappingPosition::ActionInput
                && let Some(input) = inputs
                    .clone()
                    .find(|input| input.span.contains_span(key.key.span))
            {
                report_misspelling(
                    report,
                    key,
                    &documented_input_keys(input),
                    KeyOwner::Input(&input.id.value),
                );
            }
        }
    }
}

fn documented_input_keys(input: &ActionInput) -> [(&'static str, bool); 4] {
    [
        ("description", input.description.is_some()),
        ("required", input.required.is_some()),
        ("default", input.default.is_some()),
        ("deprecationMessage", input.deprecation_message.is_some()),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyOwner<'manifest> {
    Manifest,
    Input(&'manifest str),
}

fn report_misspelling(
    report: &mut Reporter,
    key: &UnknownKey,
    documented: &[(&'static str, bool)],
    owner: KeyOwner<'_>,
) {
    let suggestion = documented
        .iter()
        .find(|(name, present)| !present && within_one_edit(&key.key.value, name));
    let Some((name, _)) = suggestion else {
        return;
    };
    let (subject, lacking) = match owner {
        KeyOwner::Manifest => (String::new(), "the manifest"),
        KeyOwner::Input(input) => (format!(" of input \"{input}\""), "the input"),
    };
    report.report_with_fix(
        &KEY_ONE_EDIT_FROM_DOCUMENTED_KEY,
        key.key.span,
        DiagnosticWording::stating(format!(
            "key \"{}\"{subject} is one edit away from \"{name}\", which {lacking} lacks, and GitHub Actions ignores \"{}\"",
            key.key.value, key.key.value
        ))
        .with_help(format!("rename it to \"{name}\"")),
        ProposedFix {
            title: format!("Rename \"{}\" to \"{name}\"", key.key.value),
            applicability: FixApplicability::NeedsReview,
            edits: vec![ProposedEdit {
                span: key.key.span,
                replacement: (*name).to_owned(),
            }],
        },
    );
}

fn within_one_edit(left: &str, right: &str) -> bool {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let (shorter, longer) = if left.len() <= right.len() {
        (&left, &right)
    } else {
        (&right, &left)
    };
    if longer.len() - shorter.len() > 1 {
        return false;
    }
    let prefix = shorter
        .iter()
        .zip(longer.iter())
        .take_while(|(left, right)| left == right)
        .count();
    if shorter.len() == longer.len() {
        shorter[prefix..]
            .iter()
            .skip(1)
            .eq(longer[prefix..].iter().skip(1))
    } else {
        shorter[prefix..].iter().eq(longer[prefix..].iter().skip(1))
    }
}
