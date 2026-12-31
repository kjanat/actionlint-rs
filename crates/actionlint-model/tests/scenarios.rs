#[path = "../examples/matrix.rs"]
#[allow(dead_code)]
mod matrix;
use actionlint_model::*;
use std::sync::Arc;

#[test]
fn correlated_matrix_rows_preserve_shell_event_and_permissions() {
    let (w, facts, rows) = matrix::fixture();
    let profiles = matrix::profiles();
    let fork = Repository {
        owner: "contributor".into(),
        name: "tools".into(),
        host: Host::Default,
    };
    let mut pr = Event::new(EventKind::PullRequest);
    pr.source = Some(ContributionSource::Fork(&fork));
    for event in [&Event::new(EventKind::Push), &pr] {
        let runs = matrix::scenarios(event, &rows, &profiles);
        let mut observed = vec![];
        for instance in w.instances(w.jobs[0].key(), &runs) {
            let test = instance.execution(&facts).unwrap().step(0).unwrap();
            let ShellResolution::Selected(shell) = test.effective_shell().unwrap().resolution
            else {
                panic!()
            };
            let row = instance.scenario().matrix.unwrap();
            let Some(Value::String(tool)) = row.get("tool") else {
                panic!()
            };
            let os = test.process().runner.os.unwrap();
            observed.push((os, tool.as_str(), shell.interpreter));
            let env = test.environment(Phase::Process);
            assert!(env.get("HOME").always_set() == (os == Os::Linux));
            assert!(env.get("USERPROFILE").always_set() == (os == Os::Windows));
            assert!(env.get("ImageOS").candidates.is_empty());
            let pull = event.kind == EventKind::PullRequest;
            assert!(env.get("GITHUB_HEAD_REF").always_set() == pull);
            assert!(
                test.permissions().effective(Scope::Contents)
                    == AccessDecision::Granted(if pull { Access::Read } else { Access::Write })
            );
        }
        assert!(
            observed
                == [
                    (Os::Linux, "node", Interpreter::Bash),
                    (Os::Windows, "deno", Interpreter::Pwsh)
                ]
        );
    }
}
fn workflow(steps: Vec<Step>) -> Workflow {
    let file = Source::new("ci.yml", "test");
    let at = file.whole();
    let mut workflow = Workflow::new(file);
    let runner = RunsOn::Expression(Expression::read(at.clone(), Read::Matrix("os".into())));
    workflow.jobs.push(Job::new(
        at.bind("test".into()),
        JobKind::Steps(Box::new(StepJob::new(at.bind(runner), steps))),
    ));
    workflow
}
#[test]
fn unknown_runner_and_opaque_action_preserve_unrelated_knowledge() {
    let at = Source::new("ci.yml", "external/build@main").whole();
    let opaque = Step::uses(Call::new(at.bind(ActionRef::Repository(
        RepositoryRef::new(
            "external",
            "build",
            "",
            RevisionRequest::Named("main".into()),
        ),
    ))));
    let key = opaque.key();
    let write = Step::run(at.bind("echo VERSION=2 >> $GITHUB_ENV".into()));
    let mut facts = Facts::default();
    let mut version = Change::new(at.bind(Effect::Environment(Entry::set("VERSION", "2"))));
    version.when = Some(Predicate::Input {
        name: "release".into(),
        value: Value::Boolean(true),
    });
    facts.set_effects(&write, vec![version]);
    let mut w = workflow(vec![
        opaque,
        write,
        Step::run(at.bind("echo $VERSION".into())),
    ]);
    w.env = Some(Setting::Literal(vec![
        at.bind(Entry::set("VERSION", "1")),
        at.bind(Entry::set("TOOL", "node")),
    ]));
    let row = MatrixRow::from([
        ("os".into(), Value::Runtime),
        ("tool".into(), "node".into()),
    ]);
    for release in [None, Some(false), Some(true)] {
        let mut scenario = Scenario {
            matrix: Some(&row),
            ..Default::default()
        };
        if let Some(b) = release {
            scenario.inputs.insert("RELEASE".into(), Value::Boolean(b));
        }
        let test = w
            .execution("test", &facts, &scenario)
            .unwrap()
            .step(2)
            .unwrap();
        assert!(matches!(
            test.effective_shell().unwrap().resolution,
            ShellResolution::UnknownPlatform
        ));
        for (key, value, expected) in [
            ("tool", "node", Match::Yes),
            ("os", "ubuntu", Match::Maybe),
            ("missing", "x", Match::No),
        ] {
            assert!(
                scenario.matches(&Predicate::Matrix {
                    key: key.into(),
                    value: value.into()
                }) == expected
            );
        }
        let env = test.environment(Phase::Expression);
        let tool = env.get("TOOL");
        assert!(
            matches!(&tool.candidates[0].origin,Origin::Unobserved(site) if site.step.key()==key && site.job==test.id().job)
        );
        assert!(tool.candidates[1].value == EnvValue::Declared(&"node".into()));
        let version = env.get("VERSION");
        assert!(version.always_set());
        assert!(
            version.candidates.len()
                == match release {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => 3,
                }
        );
        if release == Some(true) {
            assert!(version.shadowed.last().unwrap().value == EnvValue::Declared(&"1".into()));
        }
    }
}

fn call(target: Arc<Workflow>) -> Workflow {
    let mut w = Workflow::new(Source::new("outer.yml", "invoke"));
    let at = w.source.whole();
    let invocation = Call::resolved(
        at.bind(WorkflowRef::SelfRepository(
            target.source.file().path.clone(),
        )),
        target,
    );
    w.jobs.push(Job::new(
        at.bind("invoke".into()),
        JobKind::Call {
            workflow: invocation,
            secrets: Secrets::Inherit(at),
        },
    ));
    w
}

#[test]
fn caller_ceiling_and_cache_modes_cross_an_intermediate_caller() {
    let mut body = workflow(vec![]);
    let at = body.source.whole();
    body.permissions = Some(at.bind(Permissions::WriteAll));
    body.cache_mode = Some(at.bind(Setting::Literal(CacheMode::ReadWrite)));
    let body = Arc::new(body);
    let middle = Arc::new(call(body.clone()));
    let mut outer = call(middle.clone());
    outer.cache_mode = Some(at.bind(Setting::Literal(CacheMode::Read)));
    let mut facts = Facts::default();
    facts.policy.default = Some(TokenDefault {
        sources: vec![PolicyLevel::Organization],
        permissions: Permissions::ReadAll,
    });
    for allow in [true, false] {
        outer.permissions = Some(at.bind(if allow {
            Permissions::WriteAll
        } else {
            Permissions::ReadAll
        }));
        let caller = outer.caller("invoke").unwrap();
        let scenario = Scenario {
            caller: middle.caller("invoke").unwrap().via(&caller),
            ..Default::default()
        };
        let instance = body.instance(body.jobs[0].key(), &scenario).unwrap();
        assert!(matches!(
            instance.cache_grant(),
            CacheGrant::Rejected { .. }
        ));
        let grant = instance.permissions(&facts);
        if allow {
            assert!(grant.effective(Scope::Contents) == AccessDecision::Granted(Access::Write));
            assert!(grant.ceiling(Scope::Contents) == Some(Access::Write));
        } else {
            assert!(matches!(
                grant.effective(Scope::Contents),
                AccessDecision::Rejected {
                    allowed: Access::Read,
                    requested: Access::Write,
                    ..
                }
            ));
        }
    }
    assert!(!CacheMode::Read.permits(CacheMode::WriteOnly));
    assert!(!CacheMode::WriteOnly.permits(CacheMode::Read));
    assert!(CacheMode::ReadWrite.permits(CacheMode::WriteOnly));
}

#[test]
fn explicit_levels_differ_from_shorthand() {
    let mut grants = Grants::default();
    for scope in [Scope::IdToken, Scope::CopilotRequests] {
        assert!(grants.set(scope, Access::Read).is_err());
    }
    for scope in [Scope::VulnerabilityAlerts, Scope::Models] {
        assert!(grants.set(scope, Access::Write).is_err());
        assert!(Permissions::WriteAll.access(scope) == Access::Read);
    }
    assert!(Permissions::ReadAll.access(Scope::IdToken) == Access::Read);
    let mut w = workflow(vec![]);
    let mut facts = Facts::default();
    facts.policy.default = Some(TokenDefault {
        sources: vec![PolicyLevel::Repository],
        permissions: Permissions::ReadAll,
    });
    let scenario = Scenario::default();
    assert!(
        w.execution("test", &facts, &scenario)
            .unwrap()
            .permissions()
            .effective(Scope::IdToken)
            == AccessDecision::Granted(Access::None)
    );
    w.permissions = Some(w.source.whole().bind(Permissions::WriteAll));
    facts.policy.restrictions.push(Restriction {
        reason: RestrictionReason::Fork,
        limit: Limit::Scope(Scope::Contents, Access::Read),
        when: Some(Predicate::FromFork),
    });
    let grant = w
        .execution("test", &facts, &scenario)
        .unwrap()
        .permissions();
    assert!(
        grant.effective(Scope::Contents)
            == AccessDecision::Conditional {
                ceiling: Access::Write
            }
    );
    assert!(grant.effective(Scope::Actions) == AccessDecision::Granted(Access::Write));
    let body = Arc::new(w);
    let outer = call(body.clone());
    facts.policy.default = Some(TokenDefault {
        sources: vec![PolicyLevel::Enterprise],
        permissions: Permissions::WriteAll,
    });
    for boundary in [
        None,
        Some(TrustBoundary::External),
        Some(TrustBoundary::SameOrganization),
    ] {
        let mut caller = outer.caller("invoke").unwrap();
        caller.trust_boundary = boundary;
        let scenario = Scenario {
            caller: Some(caller),
            ..Default::default()
        };
        let access = body
            .execution("test", &facts, &scenario)
            .unwrap()
            .permissions()
            .effective(Scope::IdToken);
        match boundary {
            None => assert!(matches!(access, AccessDecision::Conditional { .. })),
            Some(TrustBoundary::External) => {
                assert!(matches!(access, AccessDecision::Rejected { .. }))
            }
            Some(TrustBoundary::SameOrganization | TrustBoundary::SameEnterprise) => {
                assert!(access == AccessDecision::Granted(Access::Write))
            }
        }
    }
}

#[test]
fn scoped_secrets_and_untrusted_fields_reach_the_same_output() {
    let at = Source::new("ci.yml", "echo result >> $GITHUB_OUTPUT").whole();
    let reference = Expression::read(at.clone(), Read::Secret("KEY".into()));
    let mut script = Step::run(at.bind("echo result >> $GITHUB_OUTPUT".into()));
    script.options_mut().unwrap().env =
        Some(Setting::Literal(vec![at.bind(Entry::set(
            "KEY",
            Value::Expression(reference.clone()),
        ))]));
    let mut facts = Facts::default();
    let write = Change::new(at.bind(Effect::Output(Entry::set("result", Value::Runtime))));
    facts.set_effects(&script, vec![write]);
    let mut w = workflow(vec![script]);
    let JobKind::Steps(body) = &mut w.jobs[0].kind else {
        panic!()
    };
    body.deployment = Some(Setting::Literal(Deployment {
        name: at.bind("prod".into()),
        url: None,
        deployment: None,
    }));
    let job = w.jobs[0].key();
    let mut scenario = Scenario {
        event: Some(&Event::new(EventKind::PullRequest)),
        ..Default::default()
    };
    let c = &mut scenario.attempt_mut(job).credentials;
    c.secrets.push(ScopedSecret::new(
        "KEY",
        SecretOrigin::Repository,
        CredentialStatus::Available,
    ));
    c.secrets.push(ScopedSecret::new(
        "KEY",
        SecretOrigin::Environment("prod".into()),
        CredentialStatus::Withheld(Withheld::AwaitingApproval),
    ));
    assert!(c.secret("key").unwrap().phase() == SecretPhase::JobStart);
    assert!(c.sources("KEY").last().unwrap().phase() == SecretPhase::Queue);
    c.secrets[1].availability = CredentialStatus::Available;
    let secret = c.secret("key").unwrap().key();
    let step = w
        .execution("test", &facts, &scenario)
        .unwrap()
        .step(0)
        .unwrap();
    let output = step.effects().next().unwrap().value_id();
    let from_secret = ValueAt::Secret(secret);
    let from_event =
        ValueAt::EventField(scenario.id(), vec!["pull_request".into(), "title".into()]);
    assert!(
        Declarations::from_workflow(&w)
            .expression(reference.key())
            .is_some()
    );
    let expression = ValueAt::Expression(step.id(), reference.key());
    let flows = &mut facts.provenance;
    flows.identify(
        from_secret.clone(),
        Evidence {
            trust: Trust::Trusted,
            sensitivity: Sensitivity::Sensitive,
            source: None,
        },
    );
    flows.identify(
        from_event.clone(),
        Evidence {
            trust: Trust::Untrusted,
            sensitivity: Sensitivity::Public,
            source: Some(at),
        },
    );
    flows.connect(from_secret.clone(), expression.clone(), None);
    flows.connect(expression, output.clone(), None);
    flows.connect(
        from_event,
        output.clone(),
        Some(Predicate::Event(EventKind::PullRequest)),
    );
    let step = w
        .execution("test", &facts, &scenario)
        .unwrap()
        .step(0)
        .unwrap();
    let flows = step.provenance();
    let evidence: Vec<_> = flows
        .trace(&output)
        .filter_map(|(_, link)| flows.evidence(&link.source))
        .collect();
    assert!(evidence.iter().any(|e| e.trust == Trust::Untrusted));
    assert!(
        evidence
            .iter()
            .any(|e| e.sensitivity == Sensitivity::Sensitive)
    );
    assert!(flows.consumers(&from_secret).count() == 1);
    assert!(step.credentials().by_id(secret).unwrap().availability == CredentialStatus::Available);
}

#[test]
fn inputs_state_and_context_belong_to_the_handler() {
    let src = Source::new("action.yml", "pre.js main.js");
    let at = src.whole();
    let js = Arc::new(Action::new(
        src,
        ActionKind::JavaScript {
            runtime: at.bind(NodeRuntime::Node24),
            main: at.bind("main.js".into()),
            pre: Some(Hook {
                entrypoint: at.bind("pre.js".into()),
                condition: None,
            }),
            post: None,
            outputs: vec![],
        },
    ));
    let mut call = Call::resolved(
        at.bind(ActionRef::Repository(RepositoryRef::new(
            "example",
            "action",
            "",
            RevisionRequest::Named("main".into()),
        ))),
        js,
    );
    let key = Expression::read(at.clone(), Read::Variable("INPUT_KEY".into()));
    call.inputs = Setting::Literal(vec![
        at.bind(Entry::set("extra name", "1")),
        at.bind(Entry::Computed {
            key: key.clone(),
            value: "2".into(),
        }),
    ]);
    let step = Step::uses(call);
    let mut facts = Facts::default();
    facts.set_stage_effects(
        &step,
        Stage::Pre,
        vec![
            Change::new(at.bind(Effect::SaveState(Entry::set("before", "yes")))),
            Change::new(at.bind(Effect::SaveState(Entry::Computed {
                key,
                value: "unknown".into(),
            }))),
        ],
    );
    facts.set_effects(&step, vec![]);
    let w = workflow(vec![
        step,
        Step::run(at.bind("echo".into())),
        Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
    ]);
    let mut scenario = Scenario::default();
    let attempt = scenario.attempt_mut(w.jobs[0].key());
    attempt.credentials.oidc = CredentialStatus::Available;
    attempt.credentials.actions_runtime = CredentialStatus::Available;
    attempt
        .runtime
        .push(RuntimeVariable::new("GITHUB_RUN_ID", Runtime::Actions));
    let execution = w.execution("test", &facts, &scenario).unwrap();
    let env = execution.step(0).unwrap().environment(Phase::Process);
    assert!(env.get("INPUT_EXTRA_NAME").always_set());
    assert!(env.get("STATE_before").always_set());
    assert!(env.get("UNRELATED").candidates.is_empty());
    assert!(env.get("STATE_unknown").candidates.len() == 1);
    assert!(env.get("INPUT_OTHER").candidates.len() == 1);
    assert!(env.get("ACTIONS_RUNTIME_TOKEN").always_set());
    let script = execution.step(1).unwrap().environment(Phase::Process);
    assert!(script.get("INPUT_EXTRA_NAME").candidates.is_empty());
    assert!(script.get("STATE_before").candidates.is_empty());
    assert!(script.get("ACTIONS_RUNTIME_TOKEN").candidates.is_empty());
    assert!(script.get("GITHUB_RUN_ID").always_set());
    assert!(
        script.get("ACTIONS_ID_TOKEN_REQUEST_TOKEN").candidates[0].value
            == EnvValue::Credential(Credential::OidcRequest)
    );
    assert!(
        execution
            .step(2)
            .unwrap()
            .environment(Phase::Process)
            .layers()
            .is_empty()
    );
}

#[test]
fn host_image_and_tool_paths_do_not_leak_into_containers() {
    let at = Source::new("ci.yml", "image").whole();
    let mut w = workflow(vec![Step::run(at.bind("pwd".into()))]);
    let JobKind::Steps(body) = &mut w.jobs[0].kind else {
        panic!()
    };
    body.container = Some(Setting::Literal(Container::new(at.bind("alpine".into()))));
    let mut profile = RunnerProfile {
        tool_cache: Some("/host/cache".into()),
        temp: Some("/host/tmp".into()),
        ..Default::default()
    };
    profile
        .namespace
        .environment
        .push(RuntimeVariable::new("ImageOS", Runtime::Image));
    let mut scenario = Scenario {
        runner: Runner {
            profile: Some(&profile),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut container = ContainerRuntime::default();
    container
        .namespace
        .environment
        .push(RuntimeVariable::new("CONTAINER_ONLY", Runtime::Container));
    scenario.attempt_mut(w.jobs[0].key()).containers.job = Some(container);
    let facts = Facts::default();
    let env = w
        .execution("test", &facts, &scenario)
        .unwrap()
        .step(0)
        .unwrap()
        .environment(Phase::Process);
    assert!(env.get("ImageOS").candidates.is_empty());
    assert!(env.get("CONTAINER_ONLY").always_set());
    for name in ["RUNNER_TEMP", "RUNNER_TOOL_CACHE"] {
        assert!(env.get(name).candidates[0].value == EnvValue::Unknown);
    }
}

#[test]
fn deferred_dictionary_retains_first_spelling_and_last_value() {
    let at = Source::new("ci.yml", "background").whole();
    let mut writer = Step::run(at.bind("write".into()));
    writer.options_mut().unwrap().background = Some(at.bind(true));
    let mut facts = Facts::default();
    facts.set_effects(
        &writer,
        vec![
            Change::new(at.bind(Effect::Environment(Entry::set("a", "first")))),
            Change::new(at.bind(Effect::Environment(Entry::set("A", "last")))),
            Change::new(at.bind(Effect::Environment(Entry::set("NODE_OPTIONS", "blocked")))),
        ],
    );
    let w = workflow(vec![
        writer,
        Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
        Step::run(at.bind("read".into())),
    ]);
    let scenario = Scenario {
        runner: Runner {
            os: Some(Os::Linux),
            ..Default::default()
        },
        ..Default::default()
    };
    let vars = w
        .execution("test", &facts, &scenario)
        .unwrap()
        .step(2)
        .unwrap()
        .environment(Phase::Expression);
    assert!(vars.get("A").candidates.is_empty());
    assert!(vars.get("a").candidates[0].value == EnvValue::Declared(&"last".into()));
    assert!(vars.get("a").shadowed[0].value == EnvValue::Declared(&"first".into()));
    assert!(vars.get("NODE_OPTIONS").candidates.is_empty());
}

#[test]
fn scope_limits_preserve_bounds_without_a_default_and_respect_their_subject() {
    let mut w = workflow(vec![]);
    let job = w.jobs[0].key();
    let other = workflow(vec![]).jobs[0].key();
    let at = w.source.whole();
    let JobKind::Steps(body) = &mut w.jobs[0].kind else {
        panic!()
    };
    body.deployment = Some(Setting::Literal(Deployment {
        name: at.bind("prod".into()),
        url: None,
        deployment: None,
    }));
    let target = Arc::new(w);
    let outer = call(target.clone());
    let mut facts = Facts::default();
    for (reason, scope, level) in [
        (
            RestrictionReason::Policy(PolicyLevel::Repository),
            Scope::Contents,
            Access::None,
        ),
        (
            RestrictionReason::Deployment(job),
            Scope::Actions,
            Access::Read,
        ),
        (
            RestrictionReason::Deployment(other),
            Scope::Actions,
            Access::None,
        ),
        (
            RestrictionReason::Event(EventKind::PullRequest),
            Scope::Actions,
            Access::None,
        ),
        (
            RestrictionReason::Caller(other),
            Scope::Actions,
            Access::None,
        ),
        (
            RestrictionReason::Caller(outer.jobs[0].key()),
            Scope::Checks,
            Access::None,
        ),
        (RestrictionReason::Fork, Scope::Packages, Access::None),
    ] {
        facts.policy.restrictions.push(Restriction {
            reason,
            limit: Limit::Scope(scope, level),
            when: None,
        });
    }
    let event = Event::new(EventKind::Push);
    let scenario = Scenario {
        event: Some(&event),
        caller: outer.caller("invoke"),
        ..Default::default()
    };
    let grant = target.instance(job, &scenario).unwrap().permissions(&facts);
    assert!(grant.effective(Scope::Contents) == AccessDecision::Granted(Access::None));
    assert!(grant.effective(Scope::Checks) == AccessDecision::Granted(Access::None));
    assert!(
        grant.effective(Scope::Actions)
            == AccessDecision::Conditional {
                ceiling: Access::Read
            }
    );
    assert!(grant.ceiling(Scope::Actions) == Some(Access::Read));
    assert!(grant.effective(Scope::Packages) == AccessDecision::UnknownDefault);
    assert!(
        grant
            .limits
            .iter()
            .any(|(r, m)| matches!(r.reason, RestrictionReason::Fork) && *m == Match::Maybe)
    );
    let scenario = Scenario {
        event: Some(&Event::new(EventKind::PullRequest)),
        ..Default::default()
    };
    let grant = target.instance(job, &scenario).unwrap().permissions(&facts);
    assert!(grant.effective(Scope::Actions) == AccessDecision::Granted(Access::None));
    assert!(grant.effective(Scope::Checks) == AccessDecision::UnknownDefault);
}

#[test]
fn file_command_filter_does_not_hide_declarations_and_insertions() {
    let at = Source::new("ci.yml", "NODE_OPTIONS").whole();
    let action = Step::uses(Call::new(at.bind(ActionRef::Workspace("opaque".into()))));
    let write = Step::run(at.bind("write".into()));
    let expression = Expression::read(at.clone(), Read::Variable("KEY".into()));
    let mut facts = Facts::default();
    facts.set_effects(
        &write,
        vec![
            Change::new(at.bind(Effect::Environment(Entry::Computed {
                key: expression.clone(),
                value: "x".into(),
            }))),
            Change::new(at.bind(Effect::UnknownEnvironment)),
        ],
    );
    let mut w = workflow(vec![action, write, Step::run(at.bind("read".into()))]);
    w.env = Some(Setting::Literal(vec![
        at.bind(Entry::set("NODE_OPTIONS", "declared")),
        at.bind(Entry::Insert(expression)),
    ]));
    let scenario = Scenario::default();
    let env = w
        .execution("test", &facts, &scenario)
        .unwrap()
        .step(2)
        .unwrap()
        .environment(Phase::Expression);
    let variable = env.get("NODE_OPTIONS");
    assert!(variable.candidates.len() == 2);
    assert!(
        variable
            .candidates
            .iter()
            .all(|c| matches!(c.origin, Origin::Workflow(..)))
    );
    assert!(env.get("OTHER").candidates.len() == 4);
}

#[test]
fn conditional_deferred_key_and_definite_value_preserve_both_spellings() {
    let at = Source::new("ci.yml", "write").whole();
    let mut writer = Step::run(at.bind("write".into()));
    writer.options_mut().unwrap().background = Some(at.bind(true));
    let mut facts = Facts::default();
    let mut early = Change::new(at.bind(Effect::Environment(Entry::set("a", "early"))));
    early.when = Some(Predicate::Debug(true));
    facts.set_effects(
        &writer,
        vec![
            early,
            Change::new(at.bind(Effect::Environment(Entry::set("A", "final")))),
        ],
    );
    let w = workflow(vec![
        writer,
        Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
        Step::run(at.bind("read".into())),
    ]);
    for debug in [None, Some(true), Some(false)] {
        let scenario = Scenario {
            debug,
            runner: Runner {
                os: Some(Os::Linux),
                ..Default::default()
            },
            ..Default::default()
        };
        let vars = w
            .execution("test", &facts, &scenario)
            .unwrap()
            .step(2)
            .unwrap()
            .environment(Phase::Expression);
        for (key, condition) in [("a", true), ("A", false)] {
            let value = vars.get(key);
            if debug == Some(!condition) {
                assert!(value.candidates.is_empty());
                continue;
            }
            let [candidate] = value.candidates.as_slice() else {
                panic!()
            };
            assert!(candidate.value == EnvValue::Declared(&"final".into()));
            assert!(candidate.name.as_deref() == Some(key));
            assert!(
                candidate.applies
                    == if debug.is_none() {
                        Match::Maybe
                    } else {
                        Match::Yes
                    }
            );
            let Origin::Deferred(binding) = &candidate.origin else {
                panic!()
            };
            if debug.is_none() {
                assert!(binding.spellings().len() == 2);
                assert!(binding.spellings()[0].first.change.when == Some(Predicate::Debug(true)));
                assert!(binding.value.change.when.is_none());
            }
        }
    }
}

#[test]
fn nested_environment_bindings_identify_the_call_that_supplied_them() {
    let at = Source::new("leaf/action.yml", "run: echo").whole();
    let mut run = Step::run(at.bind("echo".into()));
    let StepKind::Run { settings, .. } = &mut run.kind else {
        panic!()
    };
    settings.shell = Some(at.bind("bash".into()));
    let composite = |path: &str, step| {
        Arc::new(Action::new(
            Source::new(path, "runs: composite"),
            ActionKind::Composite {
                steps: CompositeSteps::new(vec![step]).unwrap(),
                outputs: vec![],
            },
        ))
    };
    let leaf = composite("leaf/action.yml", run);
    let mut call = Step::uses(Call::resolved(
        at.bind(ActionRef::Workspace("leaf".into())),
        leaf,
    ));
    let binding = at.bind(Entry::set("MODE", "prod"));
    let key = binding.key();
    call.options_mut().unwrap().env = Some(Setting::Literal(vec![binding]));
    let shared = composite("shared/action.yml", call);
    let invoke = || {
        Step::uses(Call::resolved(
            at.bind(ActionRef::Workspace("shared".into())),
            shared.clone(),
        ))
    };
    let w = workflow(vec![invoke(), invoke()]);
    let facts = Facts::default();
    let scenario = Scenario::default();
    let execution = w.execution("test", &facts, &scenario).unwrap();
    let operations = [0, 1].map(|i| {
        let caller = execution.step(i).unwrap().nested(0).unwrap();
        let process = caller.nested(0).unwrap().environment(Phase::Process);
        let mode = process.get("MODE");
        let source = &mode.candidates[0].origin;
        assert!(matches!(source, Origin::Step(_,entry) if entry.key()==key));
        assert!(source.operation().unwrap() == caller.id());
        caller.id()
    });
    assert!(operations[0].step == operations[1].step);
    assert_ne!(operations[0], operations[1]);
}
