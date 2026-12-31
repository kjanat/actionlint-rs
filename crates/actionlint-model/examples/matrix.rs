//! Two correlated matrix rows shared across push and fork pull requests.
use actionlint_model::*;

const SOURCE: &str = r"on: [push, pull_request]
permissions: { contents: write }
jobs:
  test:
    strategy:
      matrix:
        include:
          - { os: ubuntu-latest, tool: node }
          - { os: windows-latest, tool: deno }
    runs-on: ${{ matrix.os }}
    steps:
      - run: ${{ matrix.tool }} --version";

fn at(source: &Source, text: &str) -> Span {
    let i = SOURCE.find(text).unwrap();
    source.span(i..i + text.len()).unwrap()
}

pub fn fixture() -> (Workflow, Facts, [MatrixRow; 2]) {
    let file = Source::local(DocumentKind::Workflow, "tools.yml", SOURCE);
    let at = |s| at(&file, s);
    let mut workflow = Workflow::new(file.clone());
    workflow.triggers = vec![
        at("push").bind(Trigger::Push(Push::default())),
        at("pull_request").bind(Trigger::PullRequest(PullRequest::default())),
    ];
    let mut grants = Grants::default();
    grants.set(Scope::Contents, Access::Write).unwrap();
    workflow.permissions = Some(at("{ contents: write }").bind(Permissions::Scopes(grants)));
    let mut include = vec![];
    let rows = [("ubuntu-latest", "node"), ("windows-latest", "deno")].map(|(os, tool)| {
        include.push(Setting::Literal(vec![
            at(os).bind(Entry::set("os", os)),
            at(tool).bind(Entry::set("tool", tool)),
        ]));
        MatrixRow::from([("os".into(), os.into()), ("tool".into(), tool.into())])
    });
    let runner = Expression::read(at("matrix.os"), Read::Matrix("os".into()));
    let script = Text::Template(vec![
        Part::Expression(Expression::read(
            at("matrix.tool"),
            Read::Matrix("tool".into()),
        )),
        Part::Text(" --version".into()),
    ]);
    let body = StepJob::new(
        at("${{ matrix.os }}").bind(RunsOn::Expression(runner)),
        vec![Step::run(at("${{ matrix.tool }} --version").bind(script))],
    );
    let mut job = Job::new(
        at("test").bind("test".into()),
        JobKind::Steps(Box::new(body)),
    );
    job.strategy = Some(Setting::Literal(Strategy {
        fields: vec![at("matrix:").bind(StrategyField::Matrix(Matrix::Axes {
            axes: vec![],
            include: Some(at("include:").bind(Setting::Literal(include))),
            exclude: None,
        }))],
    }));
    workflow.jobs.push(job);
    let mut facts = Facts::default();
    facts.policy.restrictions.push(Restriction {
        reason: RestrictionReason::Fork,
        limit: Limit::All(Permissions::ReadAll),
        when: Some(Predicate::All(vec![
            Predicate::Event(EventKind::PullRequest),
            Predicate::FromFork,
        ])),
    });
    (workflow, facts, rows)
}

pub fn profiles() -> [RunnerProfile; 2] {
    [
        (Interpreter::Bash, "HOME"),
        (Interpreter::Pwsh, "USERPROFILE"),
    ]
    .map(|(interpreter, key)| {
        let mut profile = RunnerProfile::default();
        profile
            .namespace
            .shells
            .insert(interpreter, AvailabilityOnPath::Available);
        profile
            .namespace
            .environment
            .push(RuntimeVariable::new(key, Runtime::OperatingSystem));
        profile
    })
}
pub fn scenarios<'a>(
    event: &'a Event<'a>,
    rows: &'a [MatrixRow; 2],
    profiles: &'a [RunnerProfile; 2],
) -> [Scenario<'a>; 2] {
    let root_run = WorkflowRunId::default();
    [(0, Os::Linux), (1, Os::Windows)].map(|(i, os)| Scenario {
        root_run,
        event: Some(event),
        matrix: Some(&rows[i]),
        runner: Runner {
            os: Some(os),
            profile: Some(&profiles[i]),
            hosting: Some(Hosting::GitHub),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn main() {
    let (workflow, facts, rows) = fixture();
    let profiles = profiles();
    let fork = Repository {
        owner: "contributor".into(),
        name: "tools".into(),
        host: Host::Default,
    };
    let mut pr = Event::new(EventKind::PullRequest);
    pr.source = Some(ContributionSource::Fork(&fork));
    for event in [&Event::new(EventKind::Push), &pr] {
        for scenario in scenarios(event, &rows, &profiles) {
            let test = workflow
                .execution("test", &facts, &scenario)
                .unwrap()
                .step(0)
                .unwrap();
            let ShellResolution::Selected(shell) = test.effective_shell().unwrap().resolution
            else {
                unreachable!()
            };
            let Some(Value::String(tool)) = scenario.matrix.unwrap().get("tool") else {
                unreachable!()
            };
            let AccessDecision::Granted(level) = test.permissions().effective(Scope::Contents)
            else {
                unreachable!()
            };
            println!(
                "{}  {}  {tool}  {} {}  contents {}",
                event.kind.name(),
                scenario.runner.os.unwrap().runner_name(),
                shell.interpreter.executable(),
                shell.template,
                level.name()
            );
        }
    }
}
