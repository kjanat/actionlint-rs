use actionlint_diagnostic::{DiagnosticWording, FixApplicability, Severity};
use actionlint_rule_api::{
    ActionManifestFile, GithubRunEffect, ProposedEdit, ProposedFix, Reporter, Rule, RuleCode,
    RuleContext, RuleMetadata,
};
use actionlint_workflow_model::{ActionManifest, MappingPosition};

pub struct MisspelledActionMetadataKey;

pub const KEY_ONE_EDIT_FROM_DOCUMENTED_KEY: RuleCode = RuleCode {
    name: "key-one-edit-from-documented-key",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for MisspelledActionMetadataKey {
    type Subject = ActionManifestFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "misspelled-action-metadata-key",
        description: "Report an extra top-level action manifest key one edit away from a documented key the manifest lacks",
        codes: &[&KEY_ONE_EDIT_FROM_DOCUMENTED_KEY],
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
        let extra_keys = subject
            .unrecognized
            .unknown_keys
            .iter()
            .filter(|key| key.position == MappingPosition::ActionManifestRoot);
        for key in extra_keys {
            let suggestion = documented
                .iter()
                .find(|(name, present)| !present && within_one_edit(&key.key.value, name));
            if let Some((name, _)) = suggestion {
                report.report_with_fix(
                    &KEY_ONE_EDIT_FROM_DOCUMENTED_KEY,
                    key.key.span,
                    DiagnosticWording::stating(format!(
                        "key \"{}\" is one edit away from \"{name}\", which the manifest lacks, and GitHub Actions ignores \"{}\"",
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
        }
    }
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
