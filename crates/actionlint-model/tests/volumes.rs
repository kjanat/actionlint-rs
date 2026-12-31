use actionlint_model::*;

fn mount(source: Volume, destination: &str) -> Mount {
    Mount {
        source,
        destination: ContainerPath(destination.into()),
        access: MountAccess::ReadWrite,
    }
}

fn cache(destination: &str) -> Mount {
    mount(Volume::Named("cache".into()), destination)
}

fn check_volume(writer: Vec<Mount>, reader: Vec<Mount>, root: &str, visible: bool) {
    let source = Source::new("ci.yml", "build");
    let at = source.whole();
    let docker = || {
        Step::new(
            at.clone(),
            StepKind::Docker {
                image: at.bind("docker://alpine".into()),
                args: None,
                entrypoint: None,
                inputs: Default::default(),
                options: Default::default(),
            },
        )
    };
    let producer = docker();
    let mut facts = Facts::default();
    facts.set_effects(
        &producer,
        vec![
            Change::new(at.bind(Effect::WriteFile {
                path: FilePath::Absolute("/work/result".into()),
                content: Value::Runtime,
            })),
            Change::new(at.bind(Effect::Install(Tool {
                executable: "outside".into(),
                path: FilePath::Absolute("/work/../private".into()),
                version: None,
            }))),
            Change::new(at.bind(Effect::Install(Tool {
                executable: "check".into(),
                path: FilePath::Absolute("/work/bin/check".into()),
                version: None,
            }))),
        ],
    );
    let mut workflow = Workflow::new(source);
    let steps = StepJob::new(
        at.bind(RunsOn::Labels(vec!["linux".into()])),
        vec![producer, docker()],
    );
    let job = Job::new(at.bind("build".into()), JobKind::Steps(Box::new(steps)));
    let key = job.key();
    workflow.jobs.push(job);
    let mut row = Scenario::default();
    for (i, mounts) in [writer, reader].into_iter().enumerate() {
        let id = workflow
            .execution("build", &facts, &row)
            .unwrap()
            .step(i)
            .unwrap()
            .id();
        row.attempt_mut(key).containers.actions.insert(
            id,
            ContainerRuntime {
                mounts,
                ..Default::default()
            },
        );
    }
    let run = workflow.execution("build", &facts, &row).unwrap();
    let fs = run.step(1).unwrap().filesystem();
    for suffix in ["result", "bin/check"] {
        let history = fs.file(&FilePath::Absolute(format!("{root}/{suffix}")));
        assert!(history.current() == visible.then_some(Presence::Present(FileKind::Regular)));
        assert!(history.changes.len() == usize::from(visible));
    }
    assert!(
        fs.file(&FilePath::Absolute(format!("{root}/other")))
            .changes
            .is_empty()
    );
    assert!(
        fs.file(&FilePath::Absolute(format!("{root}/../private")))
            .changes
            .is_empty()
    );
    assert!(fs.tools().count() == usize::from(visible));
    if visible {
        let (tool, effect) = fs.tools().next().unwrap();
        assert!(tool.executable == "check");
        assert!(effect.unwrap().producer.id() == run.step(0).unwrap().id());
    }
}

#[test]
fn shared_named_volumes_follow_the_relative_path() {
    for root in ["/work", "/read", "/worker"] {
        check_volume(vec![cache("/work")], vec![cache(root)], root, true);
    }
    check_volume(
        vec![cache("/work")],
        vec![cache("/work/"), mount(Volume::Anonymous, "/work/binaries")],
        "/work",
        true,
    );
}

#[test]
fn distinct_and_anonymous_volumes_do_not_share_files_or_tools() {
    check_volume(
        vec![cache("/work")],
        vec![mount(Volume::Named("other".into()), "/work")],
        "/work",
        false,
    );
    check_volume(
        vec![mount(Volume::Anonymous, "/work")],
        vec![mount(Volume::Anonymous, "/work")],
        "/work",
        false,
    );
}

#[test]
fn nested_mounts_hide_named_volume_contents_on_either_side() {
    let hidden = || {
        vec![
            cache("/work"),
            mount(Volume::Anonymous, "/work/result"),
            mount(Volume::Named("other".into()), "/work/bin"),
        ]
    };
    check_volume(hidden(), vec![cache("/work")], "/work", false);
    check_volume(vec![cache("/work")], hidden(), "/work", false);
}
