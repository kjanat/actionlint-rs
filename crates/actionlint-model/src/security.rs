//! Permission requests, startup validation, and provisioned credentials.
//! Service policy is supplied by the library consumer. A possible grant
//! and a runner receiving the corresponding credential are separate facts.
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustBoundary {
    SameOrganization,
    SameEnterprise,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLevel {
    Enterprise,
    Organization,
    Repository,
}

/// An effective default can originate in more than one governing policy.
#[derive(Debug)]
pub struct TokenDefault {
    pub sources: Vec<PolicyLevel>,
    pub permissions: Permissions,
}

#[derive(Debug)]
pub enum RestrictionReason {
    Policy(PolicyLevel),
    Fork,
    Event(EventKind),
    Deployment(JobId),
    Caller(JobId),
    Dependabot,
}

#[derive(Debug)]
pub enum Limit {
    /// A complete maximum, including implicit zeroes.
    All(Permissions),
    /// A selective maximum leaves other scopes alone.
    Scope(Scope, Access),
}
impl Limit {
    fn access(&self, scope: Scope) -> Option<Access> {
        match self {
            Self::All(p) => Some(p.access(scope)),
            Self::Scope(s, a) => (*s == scope).then_some(*a),
        }
    }
}

#[derive(Debug)]
pub struct Restriction {
    pub reason: RestrictionReason,
    pub limit: Limit,
    pub when: Option<Predicate>,
}

#[derive(Debug, Default)]
pub struct TokenPolicy {
    pub default: Option<TokenDefault>,
    /// Applied after selecting the request. For example, a fork restriction
    /// may depend on the repository's write-token setting and the event.
    pub restrictions: Vec<Restriction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessDecision {
    Granted(Access),
    /// The request exceeds an enclosing workflow's maximum.
    Rejected {
        caller: JobId,
        allowed: Access,
        requested: Access,
    },
    /// Access can vary or a caller may reject a request. See [Grant::startup].
    Conditional {
        ceiling: Access,
    },
    UnknownDefault,
}

/// A caller and the policy restrictions evaluated in its own scenario.
#[derive(Debug)]
pub struct CallerGrant<'a> {
    pub caller: Caller<'a>,
    pub limits: Vec<(&'a Restriction, Match)>,
}

#[derive(Debug)]
pub struct Grant<'a> {
    pub declared: Option<&'a Located<Permissions>>,
    pub default: Option<&'a TokenDefault>,
    /// Nearest call first. A caller without declarations inherits its parent's ceiling.
    pub callers: Vec<CallerGrant<'a>>,
    pub limits: Vec<(&'a Restriction, Match)>,
}

fn request<'a>(job: &'a Job, workflow: &'a Workflow) -> Option<&'a Located<Permissions>> {
    job.permissions.as_ref().or(workflow.permissions.as_ref())
}

impl Grant<'_> {
    /// The raw ceiling remains inspectable even when the request prevents startup.
    pub fn ceiling(&self, scope: Scope) -> Option<Access> {
        match self.effective(scope) {
            AccessDecision::Granted(a)
            | AccessDecision::Conditional { ceiling: a }
            | AccessDecision::Rejected { allowed: a, .. } => Some(a),
            AccessDecision::UnknownDefault => None,
        }
    }

    /// The scope decision assumes that startup succeeded on all other scopes.
    /// Use the provisioned grant on Credentials for observed permissions.
    pub fn effective(&self, scope: Scope) -> AccessDecision {
        self.decision(scope).0
    }

    /// Whether every caller permits startup for this scope. A conditional
    /// limit can reduce access without preventing startup.
    pub fn startup(&self, scope: Scope) -> Match {
        self.decision(scope).1
    }

    fn decision(&self, scope: Scope) -> (AccessDecision, Match) {
        let mut rank = self.default.map(|p| p.permissions.access(scope));
        let mut minimum = rank.unwrap_or(Access::None);
        let mut declared = false;
        let mut parent = None;
        let mut startup = Match::Yes;
        for (request, call, limits) in self
            .callers
            .iter()
            .rev()
            .map(|grant| {
                let c = grant.caller;
                (request(c.job(), c.workflow()), Some(c), &grant.limits)
            })
            .chain([(self.declared, None, &self.limits)])
        {
            if let Some(req) = request {
                let requested = req.value.access(scope);
                if let Some(caller) = parent {
                    if let Some(allowed) = rank
                        && requested > allowed
                    {
                        return (
                            AccessDecision::Rejected {
                                caller,
                                allowed,
                                requested,
                            },
                            Match::No,
                        );
                    }
                    if requested > minimum {
                        startup = Match::Maybe;
                    }
                }
                // The request fixes the level on paths where startup succeeded.
                // A later reduction cannot restore a rejected invocation.
                declared = true;
                rank = Some(requested);
                minimum = requested;
            }
            if let Some(call) = call {
                parent = Some(call.job().key());
                if !declared && scope == Scope::IdToken {
                    match call.trust_boundary {
                        Some(TrustBoundary::External) => {
                            rank = Some(Access::None);
                            minimum = Access::None;
                        }
                        None => minimum = Access::None,
                        Some(TrustBoundary::SameOrganization | TrustBoundary::SameEnterprise) => {}
                    }
                }
            }
            for (restriction, applies) in limits {
                let Some(limit) = restriction.limit.access(scope) else {
                    continue;
                };
                if *applies == Match::Yes {
                    rank = Some(rank.map_or(limit, |prior| prior.min(limit)));
                }
                if *applies != Match::No {
                    minimum = minimum.min(limit);
                }
            }
        }
        let Some(mut ceiling) = rank else {
            return (AccessDecision::UnknownDefault, startup);
        };
        if matches!(scope, Scope::IdToken | Scope::CopilotRequests) && ceiling == Access::Read {
            ceiling = Access::None;
        }
        let access = if startup == Match::Maybe || minimum < ceiling {
            AccessDecision::Conditional { ceiling }
        } else {
            AccessDecision::Granted(ceiling)
        };
        (access, startup)
    }
}

/// Cache save and restore are independent. In particular write-only and
/// read are incomparable. The runner's "write" spelling permits both.
impl CacheMode {
    pub fn restore(self) -> bool {
        matches!(self, Self::Read | Self::ReadWrite)
    }
    pub fn save(self) -> bool {
        matches!(self, Self::WriteOnly | Self::ReadWrite)
    }
    pub fn permits(self, requested: Self) -> bool {
        (!requested.restore() || self.restore()) && (!requested.save() || self.save())
    }
}
#[derive(Debug)]
pub enum CacheGrant<'a> {
    Default,
    Declared(&'a Located<Setting<CacheMode>>),
    Computed(&'a Expression),
    Rejected {
        limit: &'a Located<Setting<CacheMode>>,
        request: &'a Located<Setting<CacheMode>>,
    },
}
fn cache_request<'a>(
    job: &'a Job,
    workflow: &'a Workflow,
) -> Option<&'a Located<Setting<CacheMode>>> {
    job.cache_mode.as_ref().or(workflow.cache_mode.as_ref())
}

impl RestrictionReason {
    /// A reason identifies the subject. Any extra condition narrows it further.
    fn applies(&self, instance: JobInstance<'_>) -> Match {
        let scenario = instance.scenario();
        match self {
            Self::Deployment(job) => {
                Some(*job == instance.job().key() && instance.deployment().is_some()).into()
            }
            Self::Caller(job) => Some(
                scenario
                    .caller
                    .into_iter()
                    .flat_map(Caller::chain)
                    .any(|c| c.job().key() == *job),
            )
            .into(),
            Self::Event(kind) => scenario.matches(&Predicate::Event(*kind)),
            Self::Fork => scenario.matches(&Predicate::FromFork),
            Self::Policy(_) => Match::Yes,
            Self::Dependabot => scenario
                .event
                .and_then(|e| e.actor)
                .map(|name| name.eq_ignore_ascii_case("dependabot[bot]"))
                .into(),
        }
    }
}

impl TokenPolicy {
    fn limits(&self, instance: JobInstance<'_>) -> Vec<(&Restriction, Match)> {
        self.restrictions
            .iter()
            .filter_map(|r| {
                let when = r.when.as_ref().map_or(Match::Yes, |p| {
                    instance.scenario().matches_job(p, instance.job().key())
                });
                let applies = when.and(r.reason.applies(instance));
                (applies != Match::No).then_some((r, applies))
            })
            .collect()
    }
}

impl<'a> JobInstance<'a> {
    pub fn permissions(self, facts: &'a Facts) -> Grant<'a> {
        let callers = self
            .scenario
            .caller
            .into_iter()
            .flat_map(Caller::chain)
            .map(|caller| {
                let job = caller.job();
                let limits = if let Some(instance) = caller.instance() {
                    facts.policy.limits(instance)
                } else {
                    // A declaration-only chain shares the initiating event, but its
                    // matrix, inputs and observations are independent of this job.
                    let scenario = Scenario {
                        event: self.scenario.event,
                        caller: caller.chain().nth(1),
                        ..Default::default()
                    };
                    facts.policy.limits(JobInstance {
                        workflow: caller.workflow(),
                        job,
                        scenario: &scenario,
                    })
                };
                CallerGrant { caller, limits }
            })
            .collect();
        Grant {
            declared: request(self.job, self.workflow),
            default: facts.policy.default.as_ref(),
            callers,
            limits: facts.policy.limits(self),
        }
    }

    pub fn cache_grant(self) -> CacheGrant<'a> {
        let mut chain: Vec<_> = self
            .scenario
            .caller
            .into_iter()
            .flat_map(Caller::chain)
            .collect();
        chain.reverse();
        let mut current = CacheGrant::Default;
        for request in chain
            .into_iter()
            .filter_map(|c| cache_request(c.job(), c.workflow()))
            .chain(cache_request(self.job, self.workflow))
        {
            let mode = match &request.value {
                Setting::Literal(mode) => *mode,
                Setting::Expression(expr) => return CacheGrant::Computed(expr),
            };
            if let CacheGrant::Declared(limit) = current
                && let Setting::Literal(prior) = limit.value
                && !prior.permits(mode)
            {
                return CacheGrant::Rejected { limit, request };
            }
            current = CacheGrant::Declared(request);
        }
        current
    }
}
impl<'a> Execution<'a> {
    pub fn permissions(self) -> Grant<'a> {
        self.instance().permissions(self.facts())
    }
    pub fn credentials(self) -> &'a Credentials {
        &self.instance().attempt().credentials
    }
}
impl<'a> AtStep<'a> {
    pub fn permissions(&self) -> Grant<'a> {
        self.execution().permissions()
    }
    pub fn credentials(&self) -> &'a Credentials {
        self.execution().credentials()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Withheld {
    Fork,
    Dependabot,
    MissingPermission,
    NotPassed,
    AwaitingApproval,
    Policy(PolicyLevel),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CredentialStatus {
    Available,
    Absent,
    Withheld(Withheld),
    #[default]
    Unobserved,
}
impl CredentialStatus {
    pub fn present(self) -> Match {
        match self {
            Self::Available => Match::Yes,
            Self::Absent | Self::Withheld(_) => Match::No,
            Self::Unobserved => Match::Maybe,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Credential {
    GitHubToken,
    OidcRequest,
    ActionsRuntime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretOrigin {
    Organization(String),
    Repository,
    Environment(String),
    Dependabot,
    Inherited(JobId),
    Passed(BindingId),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretPhase {
    Queue,
    JobStart,
}

/// A scoped secret identity, without access to the underlying secret material.
#[derive(Debug)]
pub struct ScopedSecret {
    id: Id<Self>,
    pub name: String,
    pub origin: SecretOrigin,
    pub availability: CredentialStatus,
}
impl ScopedSecret {
    pub fn new(
        name: impl Into<String>,
        origin: SecretOrigin,
        availability: CredentialStatus,
    ) -> Self {
        Self {
            id: Id::fresh(),
            name: name.into(),
            origin,
            availability,
        }
    }
    pub fn key(&self) -> Id<Self> {
        self.id
    }
    pub fn phase(&self) -> SecretPhase {
        if matches!(self.origin, SecretOrigin::Environment(_)) {
            SecretPhase::JobStart
        } else {
            SecretPhase::Queue
        }
    }
}
#[derive(Debug, Default)]
pub struct Credentials {
    pub token: CredentialStatus,
    /// The service may omit the endpoint even if a workflow requests id-token.
    pub oidc: CredentialStatus,
    pub actions_runtime: CredentialStatus,
    pub provisioned: Option<Permissions>,
    /// Only sources relevant to this job attempt belong here.
    pub secrets: Vec<ScopedSecret>,
}
impl Credentials {
    pub fn status(&self, credential: Credential) -> CredentialStatus {
        match credential {
            Credential::GitHubToken => self.token,
            Credential::OidcRequest => self.oidc,
            Credential::ActionsRuntime => self.actions_runtime,
        }
    }

    /// Most specific first. Withheld sources remain available for inspection.
    pub fn sources(&self, name: &str) -> impl Iterator<Item = &ScopedSecret> {
        let mut sources: Vec<_> = self
            .secrets
            .iter()
            .filter(|s| s.name.eq_ignore_ascii_case(name))
            .collect();
        sources.sort_by_key(|s| match s.origin {
            SecretOrigin::Environment(_) => 0,
            SecretOrigin::Organization(_) => 2,
            SecretOrigin::Repository
            | SecretOrigin::Dependabot
            | SecretOrigin::Inherited(_)
            | SecretOrigin::Passed(_) => 1,
        });
        sources.into_iter()
    }
    pub fn secret(&self, name: &str) -> Option<&ScopedSecret> {
        self.sources(name)
            .find(|s| s.availability != CredentialStatus::Absent)
    }
    pub fn by_id(&self, id: Id<ScopedSecret>) -> Option<&ScopedSecret> {
        self.secrets.iter().find(|s| s.key() == id)
    }
}

impl Access {
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}
