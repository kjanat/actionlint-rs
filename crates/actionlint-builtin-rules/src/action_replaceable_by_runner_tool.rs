use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_project_model::DefaultShell;
use actionlint_project_model::EffectiveShell;
use actionlint_project_model::EffectiveWorkingDirectory;
use actionlint_project_model::MatrixOfJob;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::subjects::UsesStep;
use actionlint_rule_analysis::subjects::UsesStepView;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::LiteralActionInput;
use actionlint_workflow_documents::model::StepInputs;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model_queries::RunnerLabelsOfCombination;

pub struct ActionReplaceableByRunnerTool;

pub const RUNNER_TOOL_DOES_THE_SAME: RuleCode =
    RuleCode::new("runner-tool-does-the-same", Severity::Information);

struct ActionThatARunnerToolReplaces {
    owner: &'static str,
    repository: &'static str,
    tool: &'static str,
    runner_labels_with_the_tool: &'static [&'static str],
    command: fn(&InputsOfTheStep<'_>) -> Option<ReplacementCommand>,
}

struct ReplacementCommand {
    command: String,
    other_effects_of_the_action: Option<&'static str>,
}

const ACTIONS_THAT_A_RUNNER_TOOL_REPLACES: &[ActionThatARunnerToolReplaces] = &[
    ActionThatARunnerToolReplaces {
        owner: "dtolnay",
        repository: "rust-toolchain",
        tool: "rustup",
        runner_labels_with_the_tool: RUNNER_LABELS_WITH_RUSTUP,
        command: command_of_dtolnay_rust_toolchain,
    },
    ActionThatARunnerToolReplaces {
        owner: "actions-rs",
        repository: "toolchain",
        tool: "rustup",
        runner_labels_with_the_tool: RUNNER_LABELS_WITH_RUSTUP,
        command: command_of_actions_rs_toolchain,
    },
];

/// The software list of each image names Rustup. The one of `ubuntu-slim` does not.
///
/// - The label of each image: [`README.md`, lines 25 to 41][labels]
/// - Ubuntu 22.04: [x64, line 155][ubuntu-22], [Arm64, line 139][ubuntu-22-arm]
/// - Ubuntu 24.04: [x64, line 141][ubuntu-24], [Arm64, line 130][ubuntu-24-arm]
/// - Ubuntu 26.04: [x64, line 128][ubuntu-26], [Arm64, line 120][ubuntu-26-arm]
/// - Windows: [Server 2022, line 109][windows-2022], [Server 2025, line 106][windows-2025],
///   [11 Arm64, line 97][windows-11-arm]
/// - macOS 15: [x64, line 147][macos-15], [Arm64, line 142][macos-15-arm]
/// - macOS 26: [x64, line 148][macos-26], [Arm64, line 143][macos-26-arm]
/// - Xcode 27: [Arm64, line 143][xcode-27]
///
/// [labels]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/README.md?plain=1#L25-L41
/// [ubuntu-22]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/ubuntu/Ubuntu2204-Readme.md?plain=1#L155
/// [ubuntu-22-arm]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/ubuntu/Ubuntu2204-Arm64-Readme.md?plain=1#L139
/// [ubuntu-24]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/ubuntu/Ubuntu2404-Readme.md?plain=1#L141
/// [ubuntu-24-arm]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/ubuntu/Ubuntu2404-Arm64-Readme.md?plain=1#L130
/// [ubuntu-26]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/ubuntu/Ubuntu2604-Readme.md?plain=1#L128
/// [ubuntu-26-arm]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/ubuntu/Ubuntu2604-Arm64-Readme.md?plain=1#L120
/// [windows-2022]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/windows/Windows2022-Readme.md?plain=1#L109
/// [windows-2025]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/windows/Windows2025-VS2026-Readme.md?plain=1#L106
/// [windows-11-arm]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/windows/Windows11-VS2026-Arm64-Readme.md?plain=1#L97
/// [macos-15]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/macos/macos-15-Readme.md?plain=1#L147
/// [macos-15-arm]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/macos/macos-15-arm64-Readme.md?plain=1#L142
/// [macos-26]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/macos/macos-26-Readme.md?plain=1#L148
/// [macos-26-arm]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/macos/macos-26-arm64-Readme.md?plain=1#L143
/// [xcode-27]: https://github.com/actions/runner-images/blob/21e90020d532b119cd1785586e036ba5e1e6f539/images/macos/xcode-27-arm64-Readme.md?plain=1#L143
const RUNNER_LABELS_WITH_RUSTUP: &[&str] = &[
    "ubuntu-latest",
    "ubuntu-26.04",
    "ubuntu-26.04-arm",
    "ubuntu-24.04",
    "ubuntu-24.04-arm",
    "ubuntu-22.04",
    "ubuntu-22.04-arm",
    "windows-latest",
    "windows-2025",
    "windows-2025-vs2026",
    "windows-2022",
    "windows-11-arm",
    "windows-11-vs2026-arm",
    "macos-latest",
    "macos-latest-large",
    "macos-26",
    "macos-26-intel",
    "macos-26-large",
    "macos-26-xlarge",
    "macos-15",
    "macos-15-intel",
    "macos-15-large",
    "macos-15-xlarge",
    "xcode-27",
    "xcode-27-xlarge",
];

impl Rule for ActionReplaceableByRunnerTool {
    type Subject = UsesStep;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-replaceable-by-runner-tool",
        "Report an action whose work a tool on the runner image does in one run step",
        &[&RUNNER_TOOL_DOES_THE_SAME],
    );

    fn check<'project>(
        &self,
        subject: &UsesStepView<'project>,
        context: &RuleContext<'project, UsesStep>,
        report: &mut Reporter,
    ) {
        let UsesReference::Repository(called) = &subject.uses.reference else {
            return;
        };
        let Some(replaced) = ACTIONS_THAT_A_RUNNER_TOOL_REPLACES.iter().find(|replaced| {
            called.subpath.is_none()
                && called.owner.eq_ignore_ascii_case(replaced.owner)
                && called.repository.eq_ignore_ascii_case(replaced.repository)
        }) else {
            return;
        };
        let ScopeOwner::Steps(StepSequenceOwner::Job { job, .. }) = context.scope().owner else {
            return;
        };
        let another_step_can_read_its_outputs = subject.step.id.is_some();
        if another_step_can_read_its_outputs
            || !every_runner_has_one_of(
                &context.matrix_of_job(job),
                replaced.runner_labels_with_the_tool,
            )
            || !a_run_step_starts_as_the_action_does(context)
        {
            return;
        }
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let Some(replacement) = context
            .project()
            .manifest_of_action(action)
            .and_then(|manifest| InputsOfTheStep::known_before_a_run(subject.inputs, manifest))
            .and_then(|inputs| (replaced.command)(&inputs))
        else {
            return;
        };
        let other_effects = replacement
            .other_effects_of_the_action
            .map_or_else(String::new, |effects| {
                format!(" (the action also {effects})")
            });
        report.report(
            &RUNNER_TOOL_DOES_THE_SAME,
            subject.uses.occurrence_span(),
            DiagnosticWording::stating(format!(
                "action \"{}\" isn't needed, {} is already on the runner",
                called.name_with_a_readable_ref(),
                replaced.tool
            ))
            .with_help(format!("run: {}{other_effects}", replacement.command)),
        );
    }
}

fn every_runner_has_one_of(matrix: &MatrixOfJob<'_>, labels_with_the_tool: &[&str]) -> bool {
    let JobKind::StepRunning(step_running) = &matrix.job().kind else {
        return false;
    };
    step_running.container.is_none()
        && matrix.scheduled_runners().is_some_and(|runners| {
            !runners.is_empty()
                && runners.iter().all(|runner| match &runner.labels {
                    RunnerLabelsOfCombination::Known {
                        labels,
                        runner_group: None,
                    } => matches!(
                        labels.as_slice(),
                        [label] if labels_with_the_tool
                            .iter()
                            .any(|with_the_tool| with_the_tool.eq_ignore_ascii_case(label))
                    ),
                    RunnerLabelsOfCombination::Known { .. }
                    | RunnerLabelsOfCombination::Undetermined => false,
                })
        })
}

/// The commands use `&&`, which Bash, `sh` and PowerShell 7 read, and work in the workspace.
fn a_run_step_starts_as_the_action_does(context: &RuleContext<'_, UsesStep>) -> bool {
    let settings = context.inherited();
    let shell_reads_the_command = match settings.shell {
        EffectiveShell::Default(DefaultShell::OfTheRunner { .. }) => true,
        EffectiveShell::Selected { selection, .. } => selection
            .literal()
            .is_some_and(|shell| matches!(shell.as_str(), "bash" | "sh" | "pwsh")),
        EffectiveShell::Default(
            DefaultShell::OfTheJobContainer | DefaultShell::OfTheRunnerOrTheJobContainer,
        )
        | EffectiveShell::Undetermined(_) => false,
    };
    shell_reads_the_command
        && matches!(
            settings.working_directory,
            EffectiveWorkingDirectory::Workspace
        )
}

struct InputsOfTheStep<'step> {
    supplied: Vec<(&'step str, String)>,
    defaults: Vec<(&'step str, Option<String>)>,
}

impl<'step> InputsOfTheStep<'step> {
    fn known_before_a_run(
        inputs: Option<&'step Templated<StepInputs>>,
        manifest: &'step ActionManifest,
    ) -> Option<Self> {
        let entries = match inputs {
            None => &[][..],
            Some(inputs) => &inputs.literal()?.entries,
        };
        let supplied = entries
            .iter()
            .map(|entry| match entry {
                TemplatedMappingEntry::Named { name, value } => {
                    let text = value.literal()?.text_that_the_action_receives()?;
                    Some((name.value.as_str(), text))
                }
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let defaults = manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations)
            .filter_map(|declaration| {
                let default = declaration.default.as_ref()?.literal();
                Some((
                    declaration.id.value.as_str(),
                    default.and_then(LiteralActionInput::text_that_the_action_receives),
                ))
            })
            .collect();
        Some(Self { supplied, defaults })
    }

    fn are_all_among(&self, names: &[&str]) -> bool {
        self.supplied
            .iter()
            .all(|(supplied, _)| names.iter().any(|name| name.eq_ignore_ascii_case(supplied)))
    }

    /// The value of the step or the default of the manifest. An expression as default gives `None`.
    fn text(&self, name: &str) -> Option<&str> {
        let supplied = self
            .supplied
            .iter()
            .find(|(supplied, _)| supplied.eq_ignore_ascii_case(name));
        if let Some((_, text)) = supplied {
            return Some(text);
        }
        self.defaults
            .iter()
            .find(|(input, _)| input.eq_ignore_ascii_case(name))
            .map_or(Some(""), |(_, default)| default.as_deref())
    }

    fn list(&self, name: &str, is_separator: fn(char) -> bool) -> Option<Vec<&str>> {
        let items: Vec<&str> = self
            .text(name)?
            .split(is_separator)
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .collect();
        items
            .iter()
            .all(|item| is_one_plain_shell_word(item))
            .then_some(items)
    }

    /// A toolchain that `rustup` and the actions read alike. `dtolnay/rust-toolchain` also takes
    /// forms such as `stable minus 8 releases`, and reads `1.9` as a shortened `1.90`.
    ///
    /// - [`action.yml`, lines 36 to 57][toolchain-forms]
    ///
    /// [toolchain-forms]: https://github.com/dtolnay/rust-toolchain/blob/d915a31d3cb64096b97269d1c7dd6373c82e7d31/action.yml#L36-L57
    fn toolchain(&self) -> Option<&str> {
        let toolchain = self.text("toolchain")?;
        let (channel, date) = match toolchain.split_once('-') {
            None => (toolchain, None),
            Some((channel, date)) => (channel, Some(date)),
        };
        let digits = |text: &str, count: std::ops::RangeInclusive<usize>| {
            count.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
        };
        let is_a_channel = matches!(channel, "stable" | "beta" | "nightly");
        let is_a_version = match channel.split('.').collect::<Vec<_>>()[..] {
            ["1", minor] => digits(minor, 2..=3) && date.is_none() && !minor.starts_with('1'),
            ["1", minor, patch] => digits(minor, 2..=3) && digits(patch, 1..=2) && date.is_none(),
            _ => false,
        };
        let is_a_date = |date: &str| {
            matches!(
                date.split('-').collect::<Vec<_>>()[..],
                [year, month, day]
                    if digits(year, 4..=4) && digits(month, 2..=2) && digits(day, 2..=2)
            )
        };
        (is_a_version || is_a_channel && date.is_none_or(is_a_date)).then_some(toolchain)
    }
}

fn is_one_plain_shell_word(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn flags(flag: &str, values: &[&str]) -> String {
    values
        .iter()
        .map(|value| format!(" --{flag} {value}"))
        .collect()
}

/// The action sets `CARGO_REGISTRIES_CRATES_IO_PROTOCOL` for Rust 1.66 to 1.69 and
/// `CARGO_HTTP_MULTIPLEXING` for 1.70 and 1.71. Every beta and nightly from August 2023 on is a
/// later version.
///
/// - [`action.yml`, lines 142 to 166][cargo-settings]
///
/// [cargo-settings]: https://github.com/dtolnay/rust-toolchain/blob/d915a31d3cb64096b97269d1c7dd6373c82e7d31/action.yml#L142-L166
fn gets_cargo_settings_of_its_own(toolchain: &str) -> bool {
    const FIRST_MONTH_WITHOUT_SETTINGS: &str = "2023-08";
    if let Some((_, date)) = toolchain.split_once('-') {
        return date < FIRST_MONTH_WITHOUT_SETTINGS;
    }
    let minor_version = toolchain
        .split('.')
        .nth(1)
        .and_then(|minor| minor.parse::<u32>().ok());
    minor_version.is_some_and(|minor| (66..=71).contains(&minor))
}

/// - "installs a Rust toolchain using rustup": [`README.md`, line 3][readme]
/// - the inputs: [`README.md`, lines 31 to 56][inputs]
/// - the flags of the install: [`action.yml`, lines 82 to 92][install]
/// - `rustup default`: [`action.yml`, lines 111 and 112][default]
///
/// [readme]: https://github.com/dtolnay/rust-toolchain/blob/d915a31d3cb64096b97269d1c7dd6373c82e7d31/README.md?plain=1#L3
/// [inputs]: https://github.com/dtolnay/rust-toolchain/blob/d915a31d3cb64096b97269d1c7dd6373c82e7d31/README.md?plain=1#L31-L56
/// [install]: https://github.com/dtolnay/rust-toolchain/blob/d915a31d3cb64096b97269d1c7dd6373c82e7d31/action.yml#L82-L92
/// [default]: https://github.com/dtolnay/rust-toolchain/blob/d915a31d3cb64096b97269d1c7dd6373c82e7d31/action.yml#L111-L112
fn command_of_dtolnay_rust_toolchain(inputs: &InputsOfTheStep<'_>) -> Option<ReplacementCommand> {
    if !inputs.are_all_among(&["toolchain", "targets", "target", "components"]) {
        return None;
    }
    let separator = |character: char| character == ',' || character.is_whitespace();
    let toolchain = inputs.toolchain()?;
    if gets_cargo_settings_of_its_own(toolchain) {
        return None;
    }
    let mut targets = inputs.list("targets", separator)?;
    if targets.is_empty() {
        targets = inputs.list("target", separator)?;
    }
    let components = inputs.list("components", separator)?;
    let allow_downgrade = if toolchain == "nightly" && !components.is_empty() {
        " --allow-downgrade"
    } else {
        ""
    };
    Some(ReplacementCommand {
        command: format!(
            "rustup toolchain install {toolchain}{}{}{allow_downgrade} --profile minimal --no-self-update && rustup default {toolchain}",
            flags("target", &targets),
            flags("component", &components)
        ),
        other_effects_of_the_action: Some(
            "sets CARGO_HOME, CARGO_INCREMENTAL=0 and CARGO_TERM_COLOR=always",
        ),
    })
}

/// - "installs Rust toolchain with rustup help": [`README.md`, lines 9 and 10][readme]
/// - the inputs: [`README.md`, lines 57 to 66][inputs]
/// - the order of the commands: [`main.ts`, lines 32 to 84][main]
/// - the commands of `@actions-rs/core`: [`rustup.ts`, lines 96 to 150][rustup]
/// - `true` and `1` are true: [`input.ts`, lines 21 to 31][input]
///
/// [readme]: https://github.com/actions-rs/toolchain/blob/16499b5e05bf2e26879000db0c1d13f7e13fa3af/README.md?plain=1#L9-L10
/// [inputs]: https://github.com/actions-rs/toolchain/blob/16499b5e05bf2e26879000db0c1d13f7e13fa3af/README.md?plain=1#L57-L66
/// [main]: https://github.com/actions-rs/toolchain/blob/16499b5e05bf2e26879000db0c1d13f7e13fa3af/src/main.ts#L32-L84
/// [rustup]: https://github.com/actions-rs/core/blob/4487ec12063a411d19993339db585c95b354ffb4/src/commands/rustup.ts#L96-L150
/// [input]: https://github.com/actions-rs/core/blob/4487ec12063a411d19993339db585c95b354ffb4/src/input.ts#L21-L31
fn command_of_actions_rs_toolchain(inputs: &InputsOfTheStep<'_>) -> Option<ReplacementCommand> {
    if !inputs.are_all_among(&[
        "toolchain",
        "target",
        "default",
        "override",
        "profile",
        "components",
    ]) {
        return None;
    }
    let is_true = |name| Some(matches!(inputs.text(name)?, "true" | "1"));
    let toolchain = inputs.toolchain()?;
    let profile = inputs.text("profile")?;
    if !matches!(profile, "" | "minimal" | "default" | "complete") {
        return None;
    }
    let target = inputs.text("target")?;
    if !target.is_empty() && !is_one_plain_shell_word(target) {
        return None;
    }
    let components = inputs.list("components", |character| character == ',')?;
    let allow_downgrade = if toolchain == "nightly" && !components.is_empty() {
        " --allow-downgrade"
    } else {
        ""
    };
    let mut commands = Vec::new();
    if !profile.is_empty() {
        commands.push(format!("rustup set profile {profile}"));
    }
    commands.push(format!(
        "rustup toolchain install {toolchain}{}{allow_downgrade}",
        flags("component", &components)
    ));
    if is_true("default")? {
        commands.push(format!("rustup default {toolchain}"));
    }
    if is_true("override")? {
        commands.push(format!("rustup override set {toolchain}"));
    }
    if !target.is_empty() {
        commands.push(format!(
            "rustup target add --toolchain {toolchain} {target}"
        ));
    }
    Some(ReplacementCommand {
        command: commands.join(" && "),
        other_effects_of_the_action: None,
    })
}
