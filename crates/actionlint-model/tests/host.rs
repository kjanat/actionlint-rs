use actionlint_model::*;
use std::num::NonZeroU16;
use std::sync::Arc;

fn workflow(file: &Source, body: StepJob) -> Workflow {
    let mut w = Workflow::new(file.clone());
    w.jobs.push(Job::new(
        file.whole().bind("build".into()),
        JobKind::Steps(Box::new(body)),
    ));
    w
}
fn script(at: &Span, text: &str, shell: Option<&str>, cwd: Option<&str>) -> Step {
    let mut step = Step::run(at.bind(text.into()));
    let StepKind::Run { settings, .. } = &mut step.kind else {
        unreachable!()
    };
    settings.shell = shell.map(|s| at.bind(s.into()));
    settings.working_directory = cwd.map(|s| at.bind(s.into()));
    step
}
fn selected(at: &AtStep<'_>) -> ShellInvocation {
    let ShellResolution::Selected(s) = at.effective_shell().unwrap().resolution else {
        panic!()
    };
    s
}
#[test]
fn command_graph_and_script_map_are_checked() {
    let source = Source::new("x.yml", "echo à");
    let at = source.whole();
    let step = Step::run(at.bind("echo à".into()));
    let mut facts = Facts::default();
    let mut script = ScriptFacts::default();
    let command = Command::new(at.clone(), Program::Builtin("echo".into()));
    let id = command.key();
    let dangling = CommandId::fresh();
    script.commands.push(command);
    script.flow.push(ControlFlow {
        from: id,
        to: dangling,
        transfer: Transfer::Pipe,
    });
    facts.set_script(&step, Stage::Main, script);
    assert!(
        facts.validate_script(&step, Stage::Main) == Err(ScriptError::DanglingCommand(dangling))
    );
    let mut script = ScriptFacts::default();
    script.renderings.push((
        None,
        RenderedScript {
            text: "echo à".into(),
            segments: vec![Segment {
                script: 0..6,
                origin: ScriptOrigin::Source(at.clone()),
            }],
        },
    ));
    facts.set_script(&step, Stage::Main, script);
    assert!(
        facts.validate_script(&step, Stage::Main)
            == Err(ScriptError::InvalidSegment {
                rendering: 0,
                segment: 0
            })
    );
    let mut change = Change::new(at.bind(Effect::Summary("ok".into())));
    change.command = Some(id);
    facts.set_effects(&step, vec![change]);
    assert!(facts.validate_script(&step, Stage::Main) == Err(ScriptError::DanglingCommand(id)));
}

#[test]
fn declared_template_and_defaults_preserve_exit_semantics() {
    let file = Source::new("x.yml", "run: command");
    let at = file.whole();
    let steps = [
        None,
        Some("bash"),
        Some("pwsh"),
        Some("tool --script {0}"),
        Some("unsupported"),
        Some("cmd"),
    ]
    .map(|s| script(&at, "command", s, None));
    let body = StepJob::new(at.bind(RunsOn::Labels(vec!["linux".into()])), steps.into());
    let workflow = workflow(&file, body);
    let facts = Facts::default();
    let mut h = RunnerProfile::default();
    h.namespace
        .shells
        .insert(Interpreter::Bash, AvailabilityOnPath::Available);
    let scenario = Scenario {
        runner: Runner {
            os: Some(Os::Linux),
            profile: Some(&h),
            ..Default::default()
        },
        ..Default::default()
    };
    let run = workflow.execution("build", &facts, &scenario).unwrap();
    let default = selected(&run.step(0).unwrap());
    assert!(default.template == "-e {0}");
    let explicit = selected(&run.step(1).unwrap());
    assert!(explicit.template == "--noprofile --norc -e -o pipefail {0}");
    assert!(explicit.enabled.contains(&ShellOption::Pipefail));
    let ps = selected(&run.step(2).unwrap());
    assert!(matches!(
        ps.edits.as_slice(),
        [ScriptEdit::Prepend(_), ScriptEdit::Append(_)]
    ));
    assert!(selected(&run.step(3).unwrap()).template == "--script {0}");
    assert!(matches!(
        run.step(4).unwrap().effective_shell().unwrap().resolution,
        ShellResolution::Unsupported(_)
    ));
    assert!(selected(&run.step(5).unwrap()).edits == [ScriptEdit::Prepend("@echo off".into())]);
    let mut h = RunnerProfile::default();
    h.namespace
        .shells
        .insert(Interpreter::Pwsh, AvailabilityOnPath::Missing);
    let other = Scenario {
        runner: Runner {
            os: Some(Os::Windows),
            profile: Some(&h),
            ..Default::default()
        },
        ..Default::default()
    };
    let fallback = selected(
        &workflow
            .execution("build", &facts, &other)
            .unwrap()
            .step(0)
            .unwrap(),
    );
    assert!(
        fallback.interpreter == Interpreter::PowerShell
            && fallback.edits.contains(&ScriptEdit::NormalizeCrLf)
    );
}

#[test]
fn container_peers_checkout_generation_and_partial_changes() {
    let source = Source::new("ci.yml", "build");
    let at = source.whole();
    let checkout = Step::uses(Call::new(at.bind(ActionRef::Repository(
        RepositoryRef::new(
            "actions",
            "checkout",
            "",
            RevisionRequest::Named("v7".into()),
        ),
    ))));
    let build = script(&at, "generate >dist", None, None);
    let test = script(&at, "test dist", None, None);
    let mut postgres = Container::configured(Some(at.bind("postgres".into())));
    postgres.credentials = Some(Setting::Literal(RegistryCredentials {
        username: at.bind("ci".into()),
        password: CredentialRef::Expression(Expression::read(
            at.clone(),
            Read::Secret("REGISTRY".into()),
        )),
    }));
    let db = at.bind(ServiceEntry::Named {
        name: at.bind("db".into()),
        definition: Setting::Literal(Box::new(Service {
            container: postgres,
            entrypoint: Some(at.bind("postgres".into())),
            command: None,
        })),
    });
    let id = ServiceId::Named(db.key());
    let mut facts = Facts::default();
    let input = FilePath::Workspace("main.rs".into());
    let output = FilePath::Workspace("dist".into());
    let revision = Arc::new(Revision {
        repository: Arc::new(Repository {
            host: Host::Default,
            owner: "org".into(),
            name: "project".into(),
        }),
        commit: Commit("a".repeat(40)),
    });
    facts.set_effects(
        &checkout,
        vec![Change::new(at.bind(Effect::Checkout(Checkout {
            revision: CheckoutRevision::Resolved(revision),
            directory: FilePath::Workspace(String::new()),
            files: [(input.clone(), FileKind::Regular)].into(),
        })))],
    );
    let mut generator = Command::new(
        at.clone(),
        Program::Executable {
            name: "generate".into(),
            resolved: None,
        },
    );
    generator.reads.push(Accessed::File(input.clone()));
    generator.redirections.push(Redirection {
        descriptor: 1,
        redirect: Redirect::Replace(Stream::File(output.clone())),
    });
    let mut write = Change::new(at.bind(Effect::WriteFile {
        path: output.clone(),
        content: Value::Runtime,
    }));
    write.command = Some(generator.key());
    facts.set_script(
        &build,
        Stage::Main,
        ScriptFacts {
            commands: vec![generator],
            ..Default::default()
        },
    );
    let mut stop = Change::new(at.bind(Effect::Service {
        service: id,
        state: ServiceState::Stopped,
    }));
    stop.when = Some(Predicate::Debug(true));
    let mut restore = Change::new(at.bind(Effect::Restore {
        cache: Cache {
            key: "cache".into(),
            paths: vec![output.clone()],
        },
        files: [(output.clone(), FileKind::Regular)].into(),
    }));
    restore.when = Some(Predicate::Debug(true));
    facts.set_effects(
        &build,
        vec![
            write,
            restore,
            stop,
            Change::new(at.bind(Effect::Install(Tool {
                executable: "build".into(),
                path: "tool".into(),
                version: Some("1".into()),
            }))),
            Change::new(at.bind(Effect::CreateArtifact(Artifact {
                name: "build".into(),
                content: ArtifactContent::Files(vec![output.clone()]),
            }))),
        ],
    );
    let mut consumer = Command::new(at.clone(), Program::Builtin("test".into()));
    consumer.reads.push(Accessed::File(output));
    facts.set_script(
        &test,
        Stage::Main,
        ScriptFacts {
            commands: vec![consumer],
            ..Default::default()
        },
    );
    let mut body = StepJob::new(
        at.bind(RunsOn::Labels(vec!["ubuntu".into()])),
        vec![checkout, build, test],
    );
    body.container = Some(Setting::Literal(Container::new(at.bind("rust".into()))));
    body.services = Some(Setting::Literal(vec![db]));
    let w = workflow(&source, body);
    let port = NonZeroU16::new(5432).unwrap();
    for (gate, expected) in [
        (None, Match::Maybe),
        (Some(ArtifactFiles::Disabled), Match::No),
        (Some(ArtifactFiles::Server), Match::Yes),
    ] {
        let host = RunnerProfile {
            artifact_files: gate,
            ..Default::default()
        };
        let mut row = Scenario {
            runner: Runner {
                profile: Some(&host),
                workspace: Some("/work"),
                ..Default::default()
            },
            ..Default::default()
        };
        row.attempt_mut(w.jobs[0].key()).containers.job = Some(ContainerRuntime {
            workspace: Some(ContainerPath("/__w".into())),
            network: Some(Network("job".into())),
            mounts: vec![Mount {
                source: Volume::Bind(HostPath("/work".into())),
                destination: ContainerPath("/__w".into()),
                access: MountAccess::ReadWrite,
            }],
            ..Default::default()
        });
        row.attempt_mut(w.jobs[0].key()).containers.services.insert(
            id,
            ServiceRuntime {
                alias: "db".into(),
                container: ContainerRuntime {
                    network: Some(Network("job".into())),
                    ..Default::default()
                },
                state: ServiceState::Healthy,
                when: None,
            },
        );
        let run = w.execution("build", &facts, &row).unwrap();
        let generate = run.step(1).unwrap();
        assert!(generate.endpoint(id, port, Protocol::Tcp) == Some(Endpoint::Peer("db", port)));
        assert!(generate.process().workspace() == Some("/__w"));
        assert!(generate.process().container.unwrap().mounts[0].access == MountAccess::ReadWrite);
        assert!(selected(&generate).interpreter == Interpreter::Sh);
        let source = generate.file_reads().next().unwrap().2;
        assert!(source.changes[0].1.producer.step.key() == run.step(0).unwrap().step().key());
        let observer = run.step(2).unwrap();
        let read = observer.file_reads().next().unwrap().2;
        assert!(read.current() == Some(Presence::Present(FileKind::Regular)));
        assert!(read.changes[0].1.command_id() == Some(generate.commands().next().unwrap().id));
        assert!(read.changes[1].1.applies == Match::Maybe);
        let service = observer.service(id).unwrap();
        assert!(service.state.is_none() && service.transitions[0].applies == Match::Maybe);
        assert!(service.runtime.unwrap().state == ServiceState::Healthy);
        assert!(observer.filesystem().tools().next().unwrap().0.executable == "build");
        assert!(
            observer
                .artifact_list()
                .next()
                .map_or(Match::No, |(_, a)| a.applies)
                == expected
        );
    }
}

#[test]
fn absolute_and_relative_paths_respect_process_boundaries() {
    let source = Source::new("x.yml", "run");
    let at = source.whole();
    let docker = Step::new(
        at.clone(),
        StepKind::Docker {
            image: at.bind("docker://alpine".into()),
            args: None,
            entrypoint: None,
            inputs: Setting::default(),
            options: Default::default(),
        },
    );
    let a = script(&at, "create log", None, Some("a"));
    let b = script(&at, "read log", None, Some("b"));
    let absolute = FilePath::Absolute("/tmp/x".into());
    let relative = FilePath::from("log");
    let mut facts = Facts::default();
    for (step, path) in [(&docker, absolute.clone()), (&a, relative.clone())] {
        facts.set_effects(
            step,
            vec![Change::new(at.bind(Effect::WriteFile {
                path,
                content: Value::Runtime,
            }))],
        );
    }
    let workflow = workflow(
        &source,
        StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            vec![docker, a, b],
        ),
    );
    let row = Scenario::default();
    let job = workflow.execution("build", &facts, &row).unwrap();
    let fs = job.step(2).unwrap().filesystem();
    assert!(fs.file(&absolute).changes.is_empty());
    assert!(fs.file(&relative).changes.is_empty());
}

#[test]
fn observed_container_services_belong_to_one_job_attempt() {
    let source = Source::new("x.yml", "matrix.services");
    let at = source.whole();
    for inserted in [true, false] {
        let expr = Expression::read(at.clone(), Read::Matrix("services".into()));
        let mut body = StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            vec![script(&at, "whoami", None, None)],
        );
        body.container = Some(Setting::Literal(Container::new(at.bind("alpine".into()))));
        body.services = Some(if inserted {
            Setting::Literal(vec![
                at.bind(ServiceEntry::Insert(Setting::Expression(expr.clone()))),
            ])
        } else {
            Setting::Expression(expr.clone())
        });
        let mut w = workflow(&source, body);
        let mut other = StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            vec![script(&at, "pwd", None, None)],
        );
        other.container = Some(Setting::Literal(Container::new(at.bind("alpine".into()))));
        other.services = Some(Setting::Expression(expr.clone()));
        w.jobs.push(Job::new(
            at.bind("other".into()),
            JobKind::Steps(Box::new(other)),
        ));
        let job = w.jobs[0].key();
        let facts = Facts::default();
        let mut row = Scenario::default();
        let containers = &mut row.attempt_mut(job).containers;
        containers.job = Some(ContainerRuntime {
            workspace: Some(ContainerPath("/work".into())),
            ..Default::default()
        });
        for name in ["db", "cache"] {
            containers.services.insert(
                ServiceId::computed(&expr),
                ServiceRuntime {
                    alias: name.into(),
                    container: Default::default(),
                    state: ServiceState::Running,
                    when: None,
                },
            );
        }
        let step = w.execution("build", &facts, &row).unwrap().step(0).unwrap();
        assert!(step.process().workspace() == Some("/work"));
        assert!(step.service_instances().count() == 2);
        let db = step.service_instances().next().unwrap().id;
        assert!(
            step.service_instances()
                .all(|s| matches!(s.origin,ServiceOrigin::Mapping(e) if e.key()==expr.key()))
        );
        let other = w.execution("other", &facts, &row).unwrap().step(0).unwrap();
        assert!(other.process().workspace().is_none() && other.service_instances().count() == 0);
        row.retry(job).unwrap();
        let retry = w.execution("build", &facts, &row).unwrap().step(0).unwrap();
        assert!(retry.process().workspace().is_none() && retry.service_instances().count() == 0);
        assert!(retry.service(db).is_none());
    }
}

#[test]
fn absent_fallback_never_appears_among_possible_shells() {
    let source = Source::new("x.yml", "run");
    let at = source.whole();
    let w = workflow(
        &source,
        StepJob::new(
            at.bind(RunsOn::Labels(vec!["host".into()])),
            vec![script(&at, "true", None, None)],
        ),
    );
    let facts = Facts::default();
    for (os, primary, fallback) in [
        (Os::Linux, Interpreter::Bash, Interpreter::Sh),
        (Os::Windows, Interpreter::Pwsh, Interpreter::PowerShell),
    ] {
        let mut profile = RunnerProfile::default();
        profile
            .namespace
            .shells
            .insert(fallback.clone(), AvailabilityOnPath::Missing);
        let row = Scenario {
            runner: Runner {
                os: Some(os),
                profile: Some(&profile),
                ..Default::default()
            },
            ..Default::default()
        };
        let step = w.execution("build", &facts, &row).unwrap().step(0).unwrap();
        let ShellResolution::Alternatives {
            candidates,
            missing_fallback,
        } = step.effective_shell().unwrap().resolution
        else {
            panic!()
        };
        assert!(candidates.len() == 1 && candidates[0].interpreter == primary);
        assert!(missing_fallback == Some(fallback));
    }
}

#[test]
fn docker_install_requires_shared_path_and_case_follows_filesystem() {
    let source = Source::new("x.yml", "run");
    let at = source.whole();
    let docker = Step::new(
        at.clone(),
        StepKind::Docker {
            image: at.bind("docker://alpine".into()),
            args: None,
            entrypoint: None,
            inputs: Setting::default(),
            options: Default::default(),
        },
    );
    let writer = script(&at, "build", None, Some("build"));
    let reader = script(&at, "inspect", None, Some("BUILD"));
    let mut facts = Facts::default();
    let install = |name: &str, path: FilePath| {
        Change::new(at.bind(Effect::Install(Tool {
            executable: name.into(),
            path,
            version: None,
        })))
    };
    facts.set_effects(
        &docker,
        vec![
            install("private", FilePath::Absolute("/usr/bin/test".into())),
            install("shared", FilePath::Absolute("/work/b".into())),
        ],
    );
    facts.set_effects(
        &writer,
        vec![Change::new(at.bind(Effect::WriteFile {
            path: "file".into(),
            content: Value::Runtime,
        }))],
    );
    let w = workflow(
        &source,
        StepJob::new(
            at.bind(RunsOn::Labels(vec!["host".into()])),
            vec![docker, writer, reader],
        ),
    );
    for case in [CaseSensitivity::Insensitive, CaseSensitivity::Sensitive] {
        let mut profile = RunnerProfile::default();
        profile.namespace.case = Some(case);
        profile.namespace.files.insert(
            FilePath::Absolute("/ABC".into()),
            Presence::Present(FileKind::Regular),
        );
        let mut row = Scenario {
            runner: Runner {
                profile: Some(&profile),
                ..Default::default()
            },
            ..Default::default()
        };
        let id = w
            .execution("build", &facts, &row)
            .unwrap()
            .step(0)
            .unwrap()
            .id();
        row.resolved_paths.insert(
            id,
            [(
                FilePath::Absolute("/work/b".into()),
                FilePath::Workspace("b".into()),
            )]
            .into(),
        );
        let fs = w
            .execution("build", &facts, &row)
            .unwrap()
            .step(2)
            .unwrap()
            .filesystem();
        assert!(
            fs.tools()
                .map(|(t, _)| t.executable.as_str())
                .eq(["shared"])
        );
        assert!(
            fs.file(&FilePath::Absolute("/usr/bin/test".into()))
                .current()
                .is_none()
        );
        assert!(
            fs.file(&FilePath::Workspace("b".into()))
                .current()
                .is_some()
        );
        assert!(
            fs.file(&"FILE".into()).current().is_some() == (case == CaseSensitivity::Insensitive)
        );
        assert!(
            fs.file(&FilePath::Absolute("/abc".into()))
                .current()
                .is_some()
                == (case == CaseSensitivity::Insensitive)
        );
    }
}

#[test]
fn legacy_commands_and_external_annotations_keep_their_identity() {
    let file = Source::new("x.yml", "run");
    let at = file.whole();
    let mut facts = Facts::default();
    let writer = script(&at, "commands", None, None);
    let id = writer.key();
    let changes = [
        Effect::Legacy(LegacyCommand::SetEnv {
            entry: Entry::set("ALLOW", "yes"),
            permitted: Match::Yes,
        }),
        Effect::Legacy(LegacyCommand::SetEnv {
            entry: Entry::set("DENY", "no"),
            permitted: Match::No,
        }),
        Effect::Legacy(LegacyCommand::SetOutput(Entry::set("tag", "one"))),
        Effect::Legacy(LegacyCommand::SaveState(Entry::set("key", "one"))),
        Effect::Legacy(LegacyCommand::AddPath {
            path: "bin".into(),
            permitted: Match::Maybe,
        }),
        Effect::Command(WorkflowCommand::RemoveMatcher(MatcherSelector::Owner(
            "gcc".into(),
        ))),
        Effect::Command(WorkflowCommand::RemoveMatcher(MatcherSelector::File(
            "gcc.json".into(),
        ))),
        Effect::Command(WorkflowCommand::Annotation {
            level: AnnotationLevel::Error,
            message: "unclosed brace".into(),
            title: Some("syntax".into()),
            location: Some(AnnotationLocation::File {
                path: "file.rs".into(),
                line: Some(42),
                end_line: Some(43),
                column: Some(7),
                end_column: None,
            }),
        }),
    ];
    facts.set_effects(
        &writer,
        changes
            .into_iter()
            .map(|c| Change::new(at.bind(c)))
            .collect(),
    );
    let w = workflow(
        &file,
        StepJob::new(
            at.bind(RunsOn::Labels(vec!["host".into()])),
            vec![writer, script(&at, "read", None, None)],
        ),
    );
    let row = Scenario::default();
    let job = w.execution("build", &facts, &row).unwrap();
    let step = job.step(1).unwrap();
    let env = step.environment(Phase::Expression);
    assert!(env.get("ALLOW").always_set() && env.get("DENY").candidates.is_empty());
    assert!(step.filesystem().path_additions().next().unwrap().1.applies == Match::Maybe);
    let output = step
        .output(&StepOutputRef {
            step: id,
            name: "tag".into(),
        })
        .unwrap();
    assert!(matches!(
        output.writes[0].change.operation.value,
        Effect::Legacy(LegacyCommand::SetOutput(_))
    ));
    assert!(step.previous_effects().count() == 3);
    let logs = job
        .step(0)
        .unwrap()
        .effects()
        .filter(|e| e.change.operation.value.visibility() == Visibility::RunnerLog)
        .map(|e| &e.change.operation.value)
        .collect::<Vec<_>>();
    assert!(matches!(
        logs.as_slice(),
        [
            Effect::Command(WorkflowCommand::RemoveMatcher(MatcherSelector::Owner(_))),
            Effect::Command(WorkflowCommand::RemoveMatcher(MatcherSelector::File(_))),
            Effect::Command(WorkflowCommand::Annotation {
                title: Some(_),
                location: Some(AnnotationLocation::File { line: Some(42), .. }),
                ..
            })
        ]
    ));
}

#[test]
fn shell_lookup_uses_the_process_namespace_and_preserves_requested_case() {
    let source = Source::new("x.yml", "shell: BASH");
    let at = source.whole();
    let mut body = StepJob::new(
        at.bind(RunsOn::Labels(vec!["linux".into()])),
        vec![
            script(&at, "echo ok", Some("BASH"), None),
            script(&at, "echo ok", Some("Tool -F {0}"), None),
            script(&at, "echo ok", Some("PWSH"), None),
        ],
    );
    body.container = Some(Setting::Literal(Container::new(at.bind("image".into()))));
    let workflow = workflow(&source, body);
    let facts = Facts::default();
    let mut host = RunnerProfile::default();
    host.namespace.case = Some(CaseSensitivity::Insensitive);
    let mut scenario = Scenario {
        runner: Runner {
            profile: Some(&host),
            ..Default::default()
        },
        ..Default::default()
    };
    let job = workflow.jobs[0].key();
    let mut runtime = ContainerRuntime::default();
    runtime
        .namespace
        .shells
        .insert(Interpreter::Bash, AvailabilityOnPath::Available);
    scenario.attempt_mut(job).containers.job = Some(runtime);
    let resolution = |s: &Scenario<'_>, i| {
        workflow
            .execution("build", &facts, s)
            .unwrap()
            .step(i)
            .unwrap()
            .effective_shell()
            .unwrap()
            .resolution
    };
    assert!(matches!(
        resolution(&scenario, 0),
        ShellResolution::UnverifiedSpelling { .. }
    ));
    let namespace = &mut scenario
        .attempt_mut(job)
        .containers
        .job
        .as_mut()
        .unwrap()
        .namespace;
    namespace.case = Some(CaseSensitivity::Sensitive);
    namespace.shells.insert(
        Interpreter::Custom("BASH".into()),
        AvailabilityOnPath::Missing,
    );
    assert!(
        matches!(resolution(&scenario,0), ShellResolution::Missing(Interpreter::Custom(s)) if s == "BASH")
    );
    scenario
        .attempt_mut(job)
        .containers
        .job
        .as_mut()
        .unwrap()
        .namespace
        .case = Some(CaseSensitivity::Insensitive);
    assert!(
        matches!(resolution(&scenario,0), ShellResolution::Selected(s) if s.interpreter == Interpreter::Bash)
    );
    assert!(
        matches!(resolution(&scenario,1), ShellResolution::Selected(s) if s.interpreter.executable() == "Tool" && s.template == "-F {0}")
    );
    assert!(matches!(resolution(&scenario,2), ShellResolution::Selected(s) if s.edits.is_empty()));
    let id = workflow
        .execution("build", &facts, &scenario)
        .unwrap()
        .step(0)
        .unwrap()
        .id();
    scenario
        .shell_invocations
        .insert(id, ShellResolution::Missing(Interpreter::Bash));
    assert!(matches!(
        resolution(&scenario, 0),
        ShellResolution::Missing(Interpreter::Bash)
    ));
}

#[test]
fn empty_composite_shell_uses_the_platform_default_without_job_defaults() {
    let source = Source::new("action.yml", "shell: ''");
    let at = source.whole();
    let action = Arc::new(Action::new(
        source.clone(),
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![script(&at, "echo ok", Some(""), None)]).unwrap(),
            outputs: vec![],
        },
    ));
    for (os, inside, expected) in [
        (Os::Linux, false, Interpreter::Bash),
        (Os::Windows, false, Interpreter::Pwsh),
        (Os::Linux, true, Interpreter::Sh),
    ] {
        let file = Source::new("ci.yml", "uses: ./local");
        let invocation = Step::uses(Call::resolved(
            file.whole().bind(ActionRef::Workspace("./local".into())),
            action.clone(),
        ));
        let mut body = StepJob::new(
            file.whole().bind(RunsOn::Labels(vec!["test".into()])),
            vec![invocation],
        );
        body.defaults = Some(file.whole().bind(Setting::Literal(Defaults {
            shell: Some(file.whole().bind("python".into())),
            working_directory: None,
        })));
        if inside {
            body.container = Some(Setting::Literal(Container::new(
                file.whole().bind("image".into()),
            )));
        }
        let workflow = workflow(&file, body);
        let facts = Facts::default();
        let mut profile = RunnerProfile::default();
        profile
            .namespace
            .shells
            .insert(expected.clone(), AvailabilityOnPath::Available);
        let row = Scenario {
            runner: Runner {
                os: Some(os),
                profile: Some(&profile),
                ..Default::default()
            },
            ..Default::default()
        };
        let inner = workflow
            .execution("build", &facts, &row)
            .unwrap()
            .step(0)
            .unwrap()
            .nested(0)
            .unwrap();
        let shell = selected(&inner);
        assert!(shell.interpreter == expected);
        if os == Os::Linux {
            assert!(shell.template == "-e {0}");
        }
    }
}

#[test]
fn service_startup_uses_job_inputs_inside_composites() {
    let source = Source::new("ci.yml", "services");
    let at = source.whole();
    let mut action = Action::new(
        Source::new("action.yml", "steps:"),
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![script(&at, "connect", Some("sh"), None)]).unwrap(),
            outputs: vec![],
        },
    );
    action.inputs.push(Input {
        id: at.bind("version".into()),
        kind: ActionInput::default(),
        description: None,
        required: None,
    });
    let mut call = Call::resolved(
        at.bind(ActionRef::Workspace("./a".into())),
        Arc::new(action),
    );
    call.inputs = Setting::Literal(vec![at.bind(Entry::set("version", "local"))]);
    let mut body = StepJob::new(
        at.bind(RunsOn::Labels(vec!["linux".into()])),
        vec![Step::uses(call)],
    );
    let expr = Expression::read(at.clone(), Read::Matrix("services".into()));
    let id = ServiceId::computed(&expr);
    body.services = Some(Setting::Expression(expr));
    let w = workflow(&source, body);
    let facts = Facts::default();
    let port = NonZeroU16::new(5432).unwrap();
    let mut row = Scenario::default();
    row.inputs.insert("version".into(), "outer".into());
    row.attempt_mut(w.jobs[0].key()).containers.services.insert(
        id,
        ServiceRuntime {
            alias: "db".into(),
            container: ContainerRuntime {
                ports: vec![PublishedPort {
                    protocol: Protocol::Tcp,
                    container: port,
                    host: Some(port),
                }],
                ..Default::default()
            },
            state: ServiceState::Healthy,
            when: Some(Predicate::Input {
                name: "version".into(),
                value: "outer".into(),
            }),
        },
    );
    let inner = w
        .execution("build", &facts, &row)
        .unwrap()
        .step(0)
        .unwrap()
        .nested(0)
        .unwrap();
    assert!(inner.service(id).unwrap().applies == Match::Yes);
    assert!(inner.endpoint(id, port, Protocol::Tcp) == Some(Endpoint::Localhost(port)));
}

#[test]
fn bind_mount_exposes_only_translated_files_and_tools() {
    let source = Source::new("ci.yml", "build");
    let at = source.whole();
    let docker = Step::new(
        at.clone(),
        StepKind::Docker {
            image: at.bind("docker://alpine".into()),
            args: None,
            entrypoint: None,
            inputs: Setting::default(),
            options: Default::default(),
        },
    );
    let mut facts = Facts::default();
    let install = |name: &str, path: &str| {
        Change::new(at.bind(Effect::Install(Tool {
            executable: name.into(),
            path: FilePath::Absolute(path.into()),
            version: None,
        })))
    };
    facts.set_effects(
        &docker,
        vec![
            install("shared", "/work/b"),
            install("private", "/srv/cache/private"),
            install("unmounted", "/work2/b"),
        ],
    );
    let setup = script(&at, "setup", None, None);
    facts.set_effects(
        &setup,
        vec![
            install("host", "/srv/cache/from-host"),
            install("hidden", "/srv/cache/private/b"),
        ],
    );
    let w = workflow(
        &source,
        StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            vec![setup, docker, script(&at, "inspect", None, None)],
        ),
    );
    let mut row = Scenario::default();
    let id = w
        .execution("build", &facts, &row)
        .unwrap()
        .step(1)
        .unwrap()
        .id();
    row.attempt_mut(w.jobs[0].key()).containers.actions.insert(
        id.clone(),
        ContainerRuntime {
            mounts: vec![
                Mount {
                    source: Volume::Bind(HostPath("/srv/cache".into())),
                    destination: ContainerPath("/work".into()),
                    access: MountAccess::ReadWrite,
                },
                Mount {
                    source: Volume::Anonymous,
                    destination: ContainerPath("/work/private".into()),
                    access: MountAccess::ReadWrite,
                },
            ],
            ..Default::default()
        },
    );
    let path = FilePath::Absolute("/srv/cache/b".into());
    row.resolved_paths.insert(
        id,
        [
            (FilePath::Absolute("/work/b".into()), path.clone()),
            (
                FilePath::Absolute("/work/from-host".into()),
                FilePath::Absolute("/srv/cache/from-host".into()),
            ),
            (
                FilePath::Absolute("/work2/b".into()),
                FilePath::Absolute("/srv/cache2/b".into()),
            ),
        ]
        .into(),
    );
    let run = w.execution("build", &facts, &row).unwrap();
    let inside = run.step(1).unwrap().filesystem();
    assert!(
        inside
            .file(&FilePath::Absolute("/work/from-host".into()))
            .current()
            .is_some()
    );
    assert!(
        inside
            .tools()
            .map(|(tool, _)| tool.executable.as_str())
            .eq(["host"])
    );
    let fs = run.step(2).unwrap().filesystem();
    assert!(fs.file(&path).current() == Some(Presence::Present(FileKind::Regular)));
    assert!(
        fs.file(&FilePath::Absolute("/srv/cache/private".into()))
            .changes
            .is_empty()
    );
    assert!(
        fs.file(&FilePath::Absolute("/srv/cache2/b".into()))
            .changes
            .is_empty()
    );
    assert!(
        fs.tools()
            .map(|(tool, _)| tool.executable.as_str())
            .eq(["host", "hidden", "shared"])
    );
}

#[test]
fn command_order_controls_file_presence_independently_of_fact_order() {
    let source = Source::new("ci.yml", "build");
    let at = source.whole();
    for transfer in [Transfer::Pipe, Transfer::Fork, Transfer::Next] {
        for reverse in [false, true] {
            let mut facts = Facts::default();
            let step = script(&at, "build", None, None);
            let path = FilePath::Workspace("out".into());
            let create = Command::new(at.clone(), Program::Builtin("create".into()));
            let remove = Command::new(at.clone(), Program::Builtin("remove".into()));
            let mut write = Change::new(at.bind(Effect::WriteFile {
                path: path.clone(),
                content: Value::Runtime,
            }));
            write.command = Some(create.key());
            let mut delete = Change::new(at.bind(Effect::RemoveFile(path.clone())));
            delete.command = Some(remove.key());
            let edge = ControlFlow {
                from: create.key(),
                to: remove.key(),
                transfer,
            };
            facts.set_script(
                &step,
                Stage::Main,
                ScriptFacts {
                    commands: vec![create, remove],
                    flow: vec![edge],
                    ..Default::default()
                },
            );
            let mut effects = vec![write, delete];
            if reverse {
                effects.reverse();
            }
            facts.set_effects(&step, effects);
            facts.validate_script(&step, Stage::Main).unwrap();
            let w = workflow(
                &source,
                StepJob::new(
                    at.bind(RunsOn::Labels(vec!["linux".into()])),
                    vec![step, script(&at, "inspect", None, None)],
                ),
            );
            let row = Scenario::default();
            let fs = w
                .execution("build", &facts, &row)
                .unwrap()
                .step(1)
                .unwrap()
                .filesystem();
            let history = fs.file(&path);
            assert!(history.changes.len() == 2);
            assert!(history.current() == (transfer == Transfer::Next).then_some(Presence::Absent));
        }
    }
}
