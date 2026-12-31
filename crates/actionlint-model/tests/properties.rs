use actionlint_model::*;

fn root(name: ContextName) -> Expression {
    Expression::read(Source::new("context", "").whole(), Read::Context(name))
}

fn field(base: Expression, key: &str) -> Expression {
    let source = Source::new("property", key);
    Expression::new(
        source.whole(),
        Expr::Property {
            base,
            name: source.whole().bind(key.into()),
        },
    )
}

fn index(base: Expression, index: Expression) -> Expression {
    Expression::new(index.source().clone(), Expr::Index { base, index })
}

#[test]
fn schema_preserves_spelling_and_result_types() {
    for (context, spelling, identity, ty) in [
        (
            ContextName::Github,
            "ref_protected",
            BuiltinProperty::Github(GithubProperty::RefProtected),
            ValueType::Boolean,
        ),
        (
            ContextName::Github,
            "artifact_cache_size_limit",
            BuiltinProperty::Github(GithubProperty::ArtifactCacheSizeLimit),
            ValueType::Number,
        ),
        (
            ContextName::Github,
            "run_number",
            BuiltinProperty::Github(GithubProperty::RunNumber),
            ValueType::String,
        ),
        (
            ContextName::Github,
            "repositoryUrl",
            BuiltinProperty::Github(GithubProperty::RepositoryUrl),
            ValueType::String,
        ),
        (
            ContextName::Job,
            "check_run_id",
            BuiltinProperty::Job(JobProperty::CheckRunId),
            ValueType::Number,
        ),
        (
            ContextName::Runner,
            "WORKSPACE",
            BuiltinProperty::Runner(RunnerProperty::Workspace),
            ValueType::String,
        ),
        (
            ContextName::Strategy,
            "job-index",
            BuiltinProperty::Strategy(StrategyProperty::JobIndex),
            ValueType::Number,
        ),
        (
            ContextName::Secrets,
            "github_token",
            BuiltinProperty::Secret(SecretProperty::GithubToken),
            ValueType::String,
        ),
    ] {
        let expr = field(root(context), spelling);
        let property = expr.builtin_property().unwrap();
        assert!(property == identity);
        assert!(property.context() == context);
        assert!(property.value_type() == ty);
        assert!(expr.selection().unwrap().1.literal() == Some(spelling));
        let literal = Expression::new(
            expr.source().clone(),
            Expr::Literal(Literal::String(spelling.into())),
        );
        assert!(index(root(context), literal).builtin_property() == Some(identity));
    }
    assert!(
        field(root(ContextName::Runner), "ref")
            .builtin_property()
            .is_none()
    );
    assert!(
        field(field(root(ContextName::Github), "event"), "ref")
            .builtin_property()
            .is_none()
    );
}

#[test]
fn selecting_a_dynamic_service_retains_the_key_and_port() {
    let selector = Expression::read(
        Source::new("ci.yml", "matrix.db").whole(),
        Read::Matrix("db".into()),
    );
    let service = index(field(root(ContextName::Job), "services"), selector.clone());
    let ports = field(service.clone(), "ports");
    assert!(ports.builtin_property() == Some(BuiltinProperty::Service(ServiceProperty::Ports)));
    assert!(
        matches!(service.selection().unwrap().1, Selector::Index(i) if i.key()==selector.key())
    );
    let port = field(ports, "5432");
    assert!(port.builtin_property() == Some(BuiltinProperty::ServicePort));
    assert!(port.builtin_property().unwrap().value_type() == ValueType::String);
    let container = field(root(ContextName::Job), "container");
    assert!(
        field(container.clone(), "network").builtin_property()
            == Some(BuiltinProperty::Container(ContainerProperty::Network))
    );
    assert!(field(container, "ports").builtin_property().is_none());
    assert!(index(service, selector).builtin_property().is_none());
}

#[test]
fn result_and_outputs_have_distinct_owners() {
    for (context, property) in [
        (
            ContextName::Jobs,
            BuiltinProperty::WorkflowJob(ResultProperty::Result),
        ),
        (
            ContextName::Needs,
            BuiltinProperty::Need(ResultProperty::Result),
        ),
    ] {
        let result = field(field(root(context), "build"), "result");
        assert!(result.builtin_property() == Some(property));
        assert!(property.context() == context);
    }
    let outputs = field(field(root(ContextName::Steps), "build"), "outputs");
    assert!(outputs.builtin_property() == Some(BuiltinProperty::Step(StepProperty::Outputs)));
    assert!(field(outputs, "conclusion").builtin_property().is_none());
}
