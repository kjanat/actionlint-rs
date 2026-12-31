use actionlint_model::*;
use std::sync::Arc;

fn workflow(path: &str, target: Option<Arc<Workflow>>) -> Workflow {
    let mut w = Workflow::new(Source::new(path, "on: workflow_call"));
    let at = w.source.whole();
    w.triggers.push(at.bind(Trigger::Call(Contract {
        inputs: vec![],
        secrets: vec![],
        outputs: vec![],
    })));
    let kind = match target {
        Some(target) => JobKind::Call {
            workflow: Call::resolved(
                at.bind(WorkflowRef::SelfRepository(
                    target.source.file().path.clone(),
                )),
                target,
            ),
            secrets: Secrets::Inherit(at.clone()),
        },
        None => JobKind::Steps(Box::new(StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            vec![],
        ))),
    };
    w.jobs.push(Job::new(at.bind("test".into()), kind));
    w
}

#[test]
fn nested_requests_use_the_callers_effective_ceiling() {
    for requested in [None, Some(Permissions::WriteAll)] {
        let mut leaf = workflow("leaf.yml", None);
        leaf.permissions = requested.map(|p| leaf.source.whole().bind(p));
        let leaf = Arc::new(leaf);
        let middle = Arc::new(workflow("middle.yml", Some(leaf.clone())));
        let mut outer = workflow("outer.yml", Some(middle.clone()));
        outer.permissions = Some(outer.source.whole().bind(Permissions::WriteAll));
        let mut facts = Facts::default();
        for (scope, when) in [
            (Scope::Contents, Predicate::Job(outer.jobs[0].key())),
            (
                Scope::Actions,
                Predicate::All(vec![
                    Predicate::Job(middle.jobs[0].key()),
                    Predicate::Debug(true),
                ]),
            ),
        ] {
            facts.policy.restrictions.push(Restriction {
                reason: RestrictionReason::Policy(PolicyLevel::Repository),
                when: Some(when),
                limit: Limit::Scope(scope, Access::Read),
            });
        }
        let scenario = Scenario::default();
        let first = outer.instance(outer.jobs[0].key(), &scenario).unwrap();
        let a = first.invocation().unwrap().scenario().unwrap();
        let second = middle.instance(middle.jobs[0].key(), &a).unwrap();
        let mut b = second.invocation().unwrap().scenario().unwrap();
        b.debug = Some(false);
        let third = leaf.instance(leaf.jobs[0].key(), &b).unwrap();
        for run in [first, second] {
            assert!(
                run.permissions(&facts).effective(Scope::Contents)
                    == AccessDecision::Granted(Access::Read)
            );
        }
        let grant = third.permissions(&facts);
        let expected = if leaf.permissions.is_some() {
            AccessDecision::Rejected {
                caller: second.job().key(),
                allowed: Access::Read,
                requested: Access::Write,
            }
        } else {
            AccessDecision::Granted(Access::Read)
        };
        assert!(grant.effective(Scope::Contents) == expected);
        assert!(
            grant.effective(Scope::Actions)
                == AccessDecision::Conditional {
                    ceiling: Access::Write
                }
        );
        assert!(grant.effective(Scope::Checks) == AccessDecision::Granted(Access::Write));
    }
}

#[test]
fn credential_sources_retain_their_status() {
    let w = workflow("ci.yml", None);
    let id = w.jobs[0].key();
    for status in [
        CredentialStatus::Withheld(Withheld::AwaitingApproval),
        CredentialStatus::Absent,
        CredentialStatus::Unobserved,
        CredentialStatus::Available,
    ] {
        let mut scenario = Scenario::default();
        let credentials = &mut scenario.attempt_mut(id).credentials;
        credentials.token = status;
        credentials.oidc = status;
        credentials.actions_runtime = status;
        let secret = ScopedSecret::new("KEY", SecretOrigin::Repository, status);
        let source = ValueAt::Secret(secret.key());
        credentials.secrets.push(secret);
        let run = w.instance(id, &scenario).unwrap();
        let mut facts = Facts::default();
        let read = Expression::read(w.source.whole(), Read::Secret("KEY".into()));
        let dest = ValueAt::JobExpression(run.run_id(), read.key());
        for value in [
            source,
            ValueAt::Token(run.run_id(), Credential::GitHubToken),
            ValueAt::Token(run.run_id(), Credential::OidcRequest),
            ValueAt::Token(run.run_id(), Credential::ActionsRuntime),
        ] {
            facts.provenance.connect(value, dest.clone(), None);
        }
        let graph = DataFlow::new(&facts, [run]).unwrap();
        let deliveries = graph.sources(&dest).map(|e| e.delivery).collect::<Vec<_>>();
        let expected = match status {
            CredentialStatus::Available => AvailabilityAtRead::Available,
            CredentialStatus::Unobserved => AvailabilityAtRead::Unobserved,
            CredentialStatus::Absent => AvailabilityAtRead::Absent,
            CredentialStatus::Withheld(reason) => {
                AvailabilityAtRead::Withheld(Suppression::Credential(reason))
            }
        };
        assert!(deliveries == [expected; 4]);
    }
}

#[test]
fn destination_conditions_use_the_selected_secret_or_event_scenario() {
    let w = workflow("ci.yml", None);
    let id = w.jobs[0].key();
    let mut facts = Facts::default();
    let events = [
        Event::new(EventKind::PullRequest),
        Event::new(EventKind::Push),
    ];
    let scenarios = events.each_ref().map(|event| {
        let mut s = Scenario {
            event: Some(event),
            ..Default::default()
        };
        let secret =
            ScopedSecret::new("KEY", SecretOrigin::Repository, CredentialStatus::Available);
        let key = ValueAt::Secret(secret.key());
        s.attempt_mut(id).credentials.secrets.push(secret);
        let field = ValueAt::EventField(s.id(), vec!["ref".into()]);
        let condition = Some(Predicate::Event(EventKind::Push));
        facts
            .provenance
            .connect(field.clone(), key.clone(), condition.clone());
        facts.provenance.connect(
            ValueAt::EventField(s.id(), vec!["head".into()]),
            field,
            condition,
        );
        s
    });
    let runs = scenarios.each_ref().map(|s| w.instance(id, s).unwrap());
    for (index, expected) in [AvailabilityAtRead::Skipped, AvailabilityAtRead::Available]
        .into_iter()
        .enumerate()
    {
        let run = runs[index];
        let key = ValueAt::Secret(run.attempt().credentials.secrets[0].key());
        let graph = DataFlow::new(&facts, runs).unwrap();
        let trace = graph.trace(&key);
        assert!(trace.len() == 2);
        for edge in trace {
            assert!(edge.delivery == expected);
        }
        let other = DataFlow::new(&facts, [runs[1 - index]]).unwrap();
        assert!(other.trace(&key).is_empty());
    }
}

#[test]
fn action_runtime_endpoints_follow_the_attempt_credential() {
    let mut w = workflow("ci.yml", None);
    let at = w.source.whole();
    let JobKind::Steps(body) = &mut w.jobs[0].kind else {
        panic!()
    };
    body.steps.push(Step::new(
        at.clone(),
        StepKind::Docker {
            image: at.bind("docker://alpine".into()),
            args: None,
            entrypoint: None,
            inputs: Default::default(),
            options: Default::default(),
        },
    ));
    let facts = Facts::default();
    for (status, expected) in [
        (CredentialStatus::Withheld(Withheld::Fork), None),
        (CredentialStatus::Absent, None),
        (CredentialStatus::Unobserved, Some(Match::Maybe)),
        (CredentialStatus::Available, Some(Match::Yes)),
    ] {
        let mut scenario = Scenario::default();
        scenario
            .attempt_mut(w.jobs[0].key())
            .credentials
            .actions_runtime = status;
        let env = w
            .execution("test", &facts, &scenario)
            .unwrap()
            .step(0)
            .unwrap()
            .environment(Phase::Process);
        for name in ["ACTIONS_RUNTIME_URL", "ACTIONS_RUNTIME_TOKEN"] {
            assert!(env.get(name).candidates.first().map(|c| c.applies) == expected);
        }
    }
}

#[test]
fn a_smaller_leaf_request_cannot_undo_a_possible_rejection() {
    for permissions in [Permissions::ReadAll, Permissions::Scopes(Grants::default())] {
        let leaf_access = permissions.access(Scope::Contents);
        let mut leaf = workflow("leaf.yml", None);
        leaf.permissions = Some(leaf.source.whole().bind(permissions));
        let leaf = Arc::new(leaf);
        let mut middle = workflow("middle.yml", Some(leaf.clone()));
        middle.permissions = Some(middle.source.whole().bind(Permissions::WriteAll));
        let middle = Arc::new(middle);
        let mut outer = workflow("outer.yml", Some(middle.clone()));
        outer.permissions = Some(outer.source.whole().bind(Permissions::WriteAll));
        let mut facts = Facts::default();
        facts.policy.restrictions.push(Restriction {
            reason: RestrictionReason::Policy(PolicyLevel::Repository),
            when: Some(Predicate::All(vec![
                Predicate::Job(outer.jobs[0].key()),
                Predicate::Debug(true),
            ])),
            limit: Limit::Scope(Scope::Contents, Access::Read),
        });
        for debug in [None, Some(true), Some(false)] {
            let scenario = Scenario {
                debug,
                ..Scenario::default()
            };
            let first = outer.instance(outer.jobs[0].key(), &scenario).unwrap();
            let a = first.invocation().unwrap().scenario().unwrap();
            let second = middle.instance(middle.jobs[0].key(), &a).unwrap();
            let b = second.invocation().unwrap().scenario().unwrap();
            let third = leaf.instance(leaf.jobs[0].key(), &b).unwrap();
            let grant = third.permissions(&facts);
            let actual = grant.effective(Scope::Contents);
            let expected = match debug {
                None => AccessDecision::Conditional {
                    ceiling: leaf_access,
                },
                Some(true) => AccessDecision::Rejected {
                    caller: first.job().key(),
                    allowed: Access::Read,
                    requested: Access::Write,
                },
                Some(false) => AccessDecision::Granted(leaf_access),
            };
            assert!(actual == expected, "expected {expected:?}, got {actual:?}");
            let startup = match debug {
                None => Match::Maybe,
                Some(true) => Match::No,
                Some(false) => Match::Yes,
            };
            assert!(first.permissions(&facts).startup(Scope::Contents) == Match::Yes);
            assert!(second.permissions(&facts).startup(Scope::Contents) == startup);
            assert!(grant.startup(Scope::Contents) == startup);
            assert!(grant.startup(Scope::Checks) == Match::Yes);
        }
    }
}
