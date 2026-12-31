//! Protection rules belong to a deployment environment. Their results
//! belong to an individual attempt, including attempts queued for approval.
//! See [GitHub's environment protection rules](https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments).
use crate::*;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reviewer {
    User(String),
    Team { organization: String, slug: String },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfReview {
    Allowed,
    Forbidden,
}

/// One reviewer must approve. A team is a single eligible reviewer.
#[derive(Debug)]
pub struct RequiredReviewers {
    eligible: Vec<Reviewer>,
    pub self_review: SelfReview,
}
impl RequiredReviewers {
    pub fn new(eligible: Vec<Reviewer>, self_review: SelfReview) -> Result<Self, Vec<Reviewer>> {
        if !(1..=6).contains(&eligible.len()) {
            return Err(eligible);
        }
        Ok(Self {
            eligible,
            self_review,
        })
    }
    pub fn eligible(&self) -> &[Reviewer] {
        &self.eligible
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaitMinutes(u16);
impl WaitMinutes {
    pub fn new(minutes: u16) -> Option<Self> {
        (1..=43200).contains(&minutes).then_some(Self(minutes))
    }
    pub fn minutes(self) -> u16 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefPattern {
    Branch(String),
    Tag(String),
}

/// Supply no ref restriction for an environment open to every branch and tag.
#[derive(Debug)]
pub enum Protection {
    Review(RequiredReviewers),
    Wait(WaitMinutes),
    ProtectedBranches,
    SelectedRefs(Vec<RefPattern>),
    Custom { app_id: u64, name: String },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminBypass {
    Allowed,
    Forbidden,
    Unobserved,
}

#[derive(Debug)]
pub enum GateDecision {
    Pending,
    Passed,
    Approved {
        user: String,
    },
    Rejected {
        reason: String,
    },
    Bypassed {
        administrator: String,
        reason: String,
    },
    Unobserved,
}

#[derive(Debug)]
pub struct Gate {
    pub requirement: Arc<Protection>,
    pub when: Option<Predicate>,
    pub decision: GateDecision,
}

/// Supplied environment resolution and checks for one attempt. A job may
/// use environment secrets even when deployment creation is disabled.
#[derive(Debug)]
pub struct DeploymentRecord {
    pub environment: String,
    pub bypass: AdminBypass,
    pub gates: Vec<Gate>,
}

#[derive(Debug)]
pub struct DeploymentView<'a> {
    pub run: JobRunId,
    pub declaration: &'a Setting<Deployment>,
    pub record: Option<&'a DeploymentRecord>,
    instance: JobInstance<'a>,
}

impl<'a> DeploymentView<'a> {
    pub fn environment(&self) -> Option<&'a str> {
        if let Some(record) = self.record {
            return Some(&record.environment);
        }
        if let Setting::Literal(decl) = self.declaration
            && let Text::Literal(name) = &decl.name.value
        {
            return Some(name);
        }
        None
    }
    /// Conditional requirements retain their predicates and supplied decisions.
    pub fn gates(&self) -> impl Iterator<Item = (&'a Gate, Match)> {
        let instance = self.instance;
        self.record
            .into_iter()
            .flat_map(|r| &r.gates)
            .filter_map(move |gate| {
                let applies = gate.when.as_ref().map_or(Match::Yes, |p| {
                    instance.scenario().matches_job(p, instance.job().key())
                });
                (applies != Match::No).then_some((gate, applies))
            })
    }
    pub fn secrets(&self) -> impl Iterator<Item = &'a ScopedSecret> {
        let name = self.environment();
        self.instance
            .attempt()
            .credentials
            .secrets
            .iter()
            .filter(move |secret| {
                matches!(&secret.origin, SecretOrigin::Environment(env)
             if name.is_some_and(|n| n.eq_ignore_ascii_case(env)))
            })
    }
}
impl<'a> JobInstance<'a> {
    pub fn deployment(self) -> Option<DeploymentView<'a>> {
        let JobKind::Steps(body) = &self.job().kind else {
            return None;
        };
        Some(DeploymentView {
            run: self.run_id(),
            declaration: body.deployment.as_ref()?,
            record: self.attempt().deployment.as_ref(),
            instance: self,
        })
    }
}
