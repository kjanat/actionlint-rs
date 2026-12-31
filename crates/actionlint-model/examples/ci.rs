use actionlint_model::*;

const CI: &str = include_str!("../../../.github/workflows/ci.yml");

fn span(file: &Source, token: &str) -> Span {
    let i = file.text().find(token).unwrap();
    file.span(i..i + token.len()).unwrap()
}

fn insert(file: &Source, expression: &str, value: Expression) -> Located<Entry> {
    let entry = span(file, &format!(r#""${{{{ insert }}}}": "{expression}""#));
    entry.bind(Entry::Insert(value))
}

pub fn ci() -> Workflow {
    let file = Source::local(DocumentKind::Workflow, ".github/workflows/ci.yml", CI);
    let mut workflow = Workflow::new(file.clone());
    workflow.name = Some(span(&file, "CI").bind("CI".into()));
    workflow
        .triggers
        .push(span(&file, "push").bind(Trigger::Push(Push {
            branches: Some(Filter::Include(vec![
                span(&file, "master").bind(Pattern::Match("master".into())),
            ])),
            ..Default::default()
        })));
    workflow
        .triggers
        .push(span(&file, "pull_request").bind(Trigger::PullRequest(PullRequest::default())));
    let mut grants = Grants::default();
    grants.set(Scope::Contents, Access::Read).unwrap();
    workflow.permissions =
        Some(span(&file, "{ contents: read }").bind(Permissions::Scopes(grants)));
    workflow.concurrency = Some(span(&file, "concurrency").bind(Concurrency::Configured {
        group: span(&file, "ci-${{ github.ref }}").bind(Text::Template(vec![
            Part::Text("ci-".into()),
            Part::Expression(Expression::new(
                span(&file, "github.ref"),
                Expr::Property {
                    base: Expression::read(
                        span(&file, "github"),
                        Read::Context(ContextName::Github),
                    ),
                    name: span(&file, "ref").bind("ref".into()),
                },
            )),
        ])),
        cancel_in_progress: Some(span(&file, "true").bind(Setting::Literal(true))),
        queue: None,
    }));
    workflow.env = Some(Setting::Literal(vec![insert(
        &file,
        "${{ fromjson(vars.CI || '{}') }}",
        Expression::new(
            span(&file, "fromjson(vars.CI || '{}')"),
            Expr::Call {
                function: Function::FromJson,
                arguments: vec![Expression::new(
                    span(&file, "vars.CI || '{}'"),
                    Expr::Binary {
                        left: Expression::read(span(&file, "vars.CI"), Read::Variable("CI".into())),
                        operator: Binary::Or,
                        right: Expression::new(
                            span(&file, "'{}'"),
                            Expr::Literal(Literal::String("{}".into())),
                        ),
                    },
                )],
            },
        ),
    )]));
    let mut steps = vec![];
    for (uses, owner, name, version) in [
        ("actions/checkout@v7", "actions", "checkout", "v7"),
        ("kjanat/mise-action@v6", "kjanat", "mise-action", "v6"),
        ("Swatinem/rust-cache@v2", "Swatinem", "rust-cache", "v2"),
    ] {
        let mut call = Call::new(span(&file, uses).bind(ActionRef::Repository(
            RepositoryRef::new(owner, name, "", RevisionRequest::Named(version.into())),
        )));
        let mut inputs = vec![];
        if name == "mise-action" {
            for (key, value) in [
                ("bootstrap", Value::Boolean(true)),
                ("bootstrap_args", "--yes --only tools,repos".into()),
                ("cache_save_post", Value::Boolean(true)),
            ] {
                inputs.push(span(&file, key).bind(Entry::set(key, value)));
            }
        }
        call.inputs = Setting::Literal(inputs);
        steps.push(Step::uses(call));
    }
    let script = file
        .span(CI.find("echo").unwrap()..CI.find("\n      - uses: actions/cache").unwrap())
        .unwrap();
    let decoded = script.text().replace("\n          ", "\n") + "\n";
    let mut producer = Step::run(script.bind(Text::Literal(decoded)));
    let name = "Locate the pnpm store and the Playwright version";
    producer.name = Some(span(&file, name).bind(name.into()));
    producer.id = Some(span(&file, "node-caches").bind("node-caches".into()));
    let producer_id = producer.key();
    steps.push(producer);

    for (index, output, field) in [(0, "pnpm-store", "path"), (1, "playwright", "key")] {
        let (offset, uses) = CI.match_indices("actions/cache@v6").nth(index).unwrap();
        let mut call = Call::new(file.span(offset..offset + uses.len()).unwrap().bind(
            ActionRef::Repository(RepositoryRef::new(
                "actions",
                "cache",
                "",
                RevisionRequest::Named("v6".into()),
            )),
        ));
        let read = span(&file, &format!("steps.node-caches.outputs.{output}"));
        let expression = Expression::read(
            read,
            Read::StepOutput(StepOutputRef {
                step: producer_id,
                name: output.into(),
            }),
        );
        let (entry, value) = if field == "key" {
            let start = offset + CI[offset..].find("runner.os").unwrap();
            let runner = file.span(start..start + "runner.os".len()).unwrap();
            let os = Expression::new(
                runner.clone(),
                Expr::Property {
                    base: Expression::read(
                        file.span(start..start + 6).unwrap(),
                        Read::Context(ContextName::Runner),
                    ),
                    name: file.span(start + 7..start + 9).unwrap().bind("os".into()),
                },
            );
            assert!(os.builtin_property() == Some(BuiltinProperty::Runner(RunnerProperty::Os)));
            (
                span(
                    &file,
                    "key: playwright-${{ runner.os }}-${{ steps.node-caches.outputs.playwright }}",
                ),
                Value::Template(vec![
                    Part::Text("playwright-".into()),
                    Part::Expression(os),
                    Part::Text("-".into()),
                    Part::Expression(expression),
                ]),
            )
        } else {
            (
                span(&file, "path: ${{ steps.node-caches.outputs.pnpm-store }}"),
                Value::Expression(expression),
            )
        };
        let mut inputs = vec![entry.bind(Entry::set(field, value))];
        if index == 0 {
            for (key, token) in [
                ("key", "key: pnpm-store-"),
                ("restore-keys", "restore-keys: pnpm-store-"),
            ] {
                let i = CI.find(token).unwrap();
                let line = CI[i..].lines().next().unwrap();
                let field_span = file.span(i..i + line.len()).unwrap();
                let start = i + line.find("runner.os").unwrap();
                let os = Expression::new(
                    file.span(start..start + 9).unwrap(),
                    Expr::Property {
                        base: Expression::read(
                            file.span(start..start + 6).unwrap(),
                            Read::Context(ContextName::Runner),
                        ),
                        name: file.span(start + 7..start + 9).unwrap().bind("os".into()),
                    },
                );
                let mut parts = vec![
                    Part::Text("pnpm-store-".into()),
                    Part::Expression(os),
                    Part::Text("-".into()),
                ];
                if key == "key" {
                    let start = i + line.find("'pnpm-lock.yaml'").unwrap();
                    parts.push(Part::Expression(Expression::new(
                        span(&file, "hashFiles('pnpm-lock.yaml')"),
                        Expr::Call {
                            function: Function::HashFiles,
                            arguments: vec![Expression::new(
                                file.span(start..start + "'pnpm-lock.yaml'".len()).unwrap(),
                                Expr::Literal(Literal::String("pnpm-lock.yaml".into())),
                            )],
                        },
                    )));
                }
                inputs.push(field_span.bind(Entry::set(key, Value::Template(parts))));
            }
        } else {
            inputs.insert(
                0,
                span(&file, "path: ~/.cache/ms-playwright")
                    .bind(Entry::set("path", "~/.cache/ms-playwright")),
            );
        }
        call.inputs = Setting::Literal(inputs);
        steps.push(Step::uses(call));
    }
    for script in ["mise deps", "turbo run check --continue"] {
        steps.push(Step::run(span(&file, script).bind(script.into())));
    }
    let mut body = StepJob::new(
        span(&file, "ubuntu-26.04").bind(RunsOn::Labels(vec!["ubuntu-26.04".into()])),
        steps,
    );
    body.env = Some(Setting::Literal(vec![
        span(&file, "CARGO_PROFILE_DEV_DEBUG: line-tables-only")
            .bind(Entry::set("CARGO_PROFILE_DEV_DEBUG", "line-tables-only")),
        insert(
            &file,
            "${{ secrets }}",
            Expression::read(span(&file, "secrets"), Read::Context(ContextName::Secrets)),
        ),
    ]));
    workflow.jobs.push(Job::new(
        span(&file, "check:").bind("check".into()),
        JobKind::Steps(Box::new(body)),
    ));
    workflow
}

pub fn facts(workflow: &Workflow) -> Facts {
    let JobKind::Steps(body) = &workflow.job("check").unwrap().kind else {
        unreachable!()
    };
    let mut facts = Facts::default();
    let checkout = &body.steps[0];
    let lock = FilePath::Workspace("pnpm-lock.yaml".into());
    facts.set_effects(
        checkout,
        vec![
            Change::new(checkout.span.bind(Effect::Checkout(Checkout {
                revision: CheckoutRevision::Trigger,
                directory: FilePath::Workspace(String::new()),
                files: [(lock.clone(), FileKind::Regular)].into(),
            }))),
            Change::new(checkout.span.bind(Effect::UnknownEnvironment)),
        ],
    );
    let mut writes = vec![];
    let mut script = ScriptFacts::default();
    let mut rendered = RenderedScript {
        text: String::new(),
        segments: vec![],
    };
    let mut pnpm = Command::new(
        span(&workflow.source, "pnpm store path"),
        Program::Executable {
            name: "pnpm".into(),
            resolved: None,
        },
    );
    pnpm.arguments = vec!["store".into(), "path".into()];
    let capture = pnpm.key();
    script.commands.push(pnpm);
    for prefix in ["echo", "node -e"] {
        let start = CI.find(prefix).unwrap();
        let line = CI[start..].lines().next().unwrap();
        let name = if prefix == "echo" {
            "pnpm-store"
        } else {
            "playwright"
        };
        let write = workflow.source.span(start..start + line.len()).unwrap();
        let start = rendered.text.len();
        rendered.text.push_str(line);
        rendered.segments.push(Segment {
            script: start..rendered.text.len(),
            origin: ScriptOrigin::Source(write.clone()),
        });
        rendered.text.push('\n');
        let mut command = if prefix == "echo" {
            let mut echo = Command::new(write.clone(), Program::Builtin("echo".into()));
            echo.arguments.push(CommandArgument::Concat(vec![
                "pnpm-store=".into(),
                CommandArgument::Capture(capture),
            ]));
            script.flow.push(ControlFlow {
                from: capture,
                to: echo.key(),
                transfer: Transfer::Substitution,
            });
            echo
        } else {
            let mut node = Command::new(
                write.clone(),
                Program::Executable {
                    name: "node".into(),
                    resolved: None,
                },
            );
            node.arguments = vec!["-e".into(), line.split('"').nth(1).unwrap().into()];
            node.reads.push(Accessed::File(lock.clone()));
            let echo = script.commands.last().unwrap().key();
            node.when = Some(Predicate::CommandSucceeds(echo));
            script.flow.push(ControlFlow {
                from: echo,
                to: node.key(),
                transfer: Transfer::OnSuccess,
            });
            node
        };
        command.redirections.push(Redirection {
            descriptor: 1,
            redirect: Redirect::Append(Stream::RunnerFile(RunnerFile::Output)),
        });
        let id = command.key();
        script.commands.push(command);
        writes.push(Change {
            command: Some(id),
            operation: write.bind(Effect::Output(Entry::set(name, Value::Runtime))),
            when: Some(Predicate::CommandSucceeds(id)),
            trust: Trust::Unknown,
        });
    }
    script.renderings.push((None, rendered));
    facts.set_script(&body.steps[3], Stage::Main, script);
    facts.set_effects(&body.steps[3], writes);
    facts
}

pub fn inspect<'a>(step: &AtStep<'a>, field: &str) -> Output<'a> {
    let StepKind::Uses { action, .. } = &step.step().kind else {
        unreachable!()
    };
    let input = binding(action.inputs.literal().unwrap(), field)
        .unwrap()
        .value
        .value()
        .unwrap();
    input
        .reads()
        .find_map(|read| {
            if let Read::StepOutput(reference) = &read.value {
                step.output(reference)
            } else {
                None
            }
        })
        .unwrap()
}

fn main() {
    let workflow = ci();
    let facts = facts(&workflow);
    let mut host = RunnerProfile::default();
    host.namespace
        .shells
        .insert(Interpreter::Bash, AvailabilityOnPath::Available);
    for event in [EventKind::Push, EventKind::PullRequest] {
        let scenario = Scenario {
            event: Some(&Event::new(event)),
            runner: Runner {
                os: Some(Os::Linux),
                profile: Some(&host),
                hosting: Some(Hosting::GitHub),
                ..Runner::default()
            },
            ..Scenario::default()
        };
        let job = workflow.execution("check", &facts, &scenario).unwrap();
        let producer = job.step(3).unwrap();
        let origin = producer.effective_shell().unwrap();
        let ShellResolution::Selected(shell) = origin.resolution else {
            unreachable!()
        };
        let Shell::UnixDefault = origin.origin else {
            unreachable!()
        };
        let AccessDecision::Granted(contents) = producer.permissions().effective(Scope::Contents)
        else {
            unreachable!()
        };
        println!(
            "{}  {} / {} / {}  {}",
            workflow.source.file().path,
            workflow.name.as_ref().unwrap().value,
            job.job().id.value,
            producer.step().id.as_ref().unwrap().value,
            event.name()
        );
        println!(
            "  {} ({})  {} {} (runner default)  contents {}",
            job.body().runs_on.span.text(),
            producer.process().runner.os.unwrap().runner_name(),
            shell.interpreter.executable(),
            shell.template,
            contents.name()
        );
        let env = producer.environment(Phase::Process);
        let variable = env.get("CARGO_PROFILE_DEV_DEBUG");
        for candidate in &variable.candidates {
            if let EnvValue::Declared(Value::String(value)) = candidate.value {
                println!(
                    "  line {}  {} = {value}",
                    candidate.origin.span().unwrap().line(),
                    variable.name
                );
            }
        }
        for source in env.additional_sources() {
            if let Some(span) = source.origin.span() {
                let reason = if matches!(source.origin, Origin::Workflow(..) | Origin::Job(..)) {
                    "insertion"
                } else {
                    "possible write by"
                };
                println!("  line {}  {reason} {}", span.line(), span.text());
            }
        }
        for command in producer.commands() {
            if let Program::Executable { name, .. } = &command.declaration.program {
                println!("  line {}  runs {name}", command.declaration.source.line());
            }
        }
        for (_, path, history) in producer.file_reads() {
            let FilePath::Workspace(path) = path else {
                continue;
            };
            for (_, source) in history.changes {
                println!("  reads {path} from {}", source.producer.step.span.text());
            }
        }
        let graph = DataFlow::new(&facts, [job.instance()]).unwrap();
        for write in producer.effects() {
            let Effect::Output(Entry::Set { name, .. }) = &write.change.operation.value else {
                continue;
            };
            for edge in graph.downstream(&write.value_id()) {
                let ValueAt::ActionBinding(ref id, binding_id) = edge.destination else {
                    continue;
                };
                let cache = graph.operation(id).unwrap();
                let binding = graph.declarations().binding(binding_id).unwrap();
                let Entry::Set { name: field, .. } = &binding.value else {
                    continue;
                };
                println!(
                    "  line {}  GITHUB_OUTPUT {name} on command success, read by {} ({field}) on line {}",
                    write.change.operation.span.line(),
                    cache.step().span.text(),
                    cache.step().span.line()
                );
            }
        }
    }
}
