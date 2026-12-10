use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContextName {
    Github,
    Env,
    Vars,
    Secrets,
    Inputs,
    Needs,
    Strategy,
    Matrix,
    Steps,
    Job,
    Jobs,
    Runner,
}

impl ContextName {
    pub const ALL: [Self; 12] = [
        Self::Github,
        Self::Env,
        Self::Vars,
        Self::Secrets,
        Self::Inputs,
        Self::Needs,
        Self::Strategy,
        Self::Matrix,
        Self::Steps,
        Self::Job,
        Self::Jobs,
        Self::Runner,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Env => "env",
            Self::Vars => "vars",
            Self::Secrets => "secrets",
            Self::Inputs => "inputs",
            Self::Needs => "needs",
            Self::Strategy => "strategy",
            Self::Matrix => "matrix",
            Self::Steps => "steps",
            Self::Job => "job",
            Self::Jobs => "jobs",
            Self::Runner => "runner",
        }
    }

    pub fn from_spelling(spelling: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|context| equals_ordinal_ignore_case(context.name(), spelling))
    }
}
