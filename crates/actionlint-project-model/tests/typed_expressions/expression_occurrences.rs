use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionPlacement;
use actionlint_project_model::typed_expressions::TypedProjectExpressions;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

const WORKFLOW: &str = indoc! {r#"
    run-name: ${{ github.s01 }}
    on:
      workflow_call:
        inputs:
          a:
            type: string
            default: ${{ github.s02 }}
        outputs:
          o:
            value: ${{ github.s03 }}
    env:
      E: ${{ github.s04 }}
      ${{ github.s05 }}: computed
    concurrency:
      group: ${{ github.s06 }}
      cancel-in-progress: ${{ github.s07 }}
    jobs:
      build:
        name: ${{ github.s08 }}
        if: github.s09
        concurrency: ${{ github.s10 }}
        strategy:
          fail-fast: ${{ github.s11 }}
          max-parallel: ${{ github.s12 }}
          matrix:
            os: ['${{ github.s13 }}', x]
            include:
              - os: ${{ github.s14 }}
                nested: { '${{ github.s15 }}': ['${{ github.s16 }}'] }
            exclude: ${{ github.s17 }}
        runs-on:
          group: ${{ github.s18 }}
          labels: ['${{ github.s19 }}']
        timeout-minutes: ${{ github.s20 }}
        cancel-timeout-minutes: ${{ github.s21 }}
        continue-on-error: ${{ github.s22 }}
        container:
          image: ${{ github.s23 }}
          env:
            C: ${{ github.s24 }}
          ports: ['${{ github.s25 }}']
          credentials:
            username: ${{ github.s26 }}
            password: ${{ github.s27 }}
        services:
          db:
            image: ${{ github.s28 }}
            env:
              D: ${{ github.s29 }}
            credentials: ${{ github.s30 }}
        env:
          J: prefix ${{ github.s31 }}
          ${{ insert }}: ${{ github.s47 }}
        environment:
          name: ${{ github.s32 }}
          url: ${{ github.s33 }}
        outputs:
          out: ${{ github.s34 }}
        defaults:
          run:
            shell: ${{ github.s35 }}
        snapshot:
          image-name: image
          if: ${{ github.s36 }}
        steps:
          - name: ${{ github.s37 }}
            if: github.s38
            continue-on-error: ${{ github.s39 }}
            timeout-minutes: ${{ github.s40 }}
            env:
              S: ${{ github.s41 }}
            working-directory: ${{ github.s42 }}
            run: echo ${{ github.s43 }}
          - uses: actions/checkout@v4
            with:
              w: ${{ github.s44 }}
          - wait: ${{ github.s48 }}
          - cancel: step-${{ github.s49 }}
      call:
        uses: ./.github/workflows/called.yml
        with:
          i: ${{ github.s45 }}
        secrets:
          t: ${{ github.s46 }}
"#};

const COMPOSITE_ACTION: &str = indoc! {r#"
    name: a
    description: b
    inputs:
      i:
        description: d
        default: ${{ github.a01 }}
    outputs:
      o:
        description: d
        value: ${{ github.a02 }}
    runs:
      using: composite
      steps:
        - name: ${{ github.a03 }}
          if: github.a04
          continue-on-error: ${{ github.a05 }}
          env:
            E: ${{ github.a06 }}
          working-directory: ${{ github.a07 }}
          shell: ${{ github.a08 }}
          run: echo ${{ github.a09 }}
        - uses: ./x
          with:
            w: ${{ github.a10 }}
"#};

const CONTAINER_ACTION: &str = indoc! {r#"
    name: c
    description: d
    runs:
      using: docker
      image: Dockerfile
      args: ['${{ inputs.c01 }}']
      env:
        E: ${{ inputs.c02 }}
      pre-if: inputs.c03
      post-if: ${{ inputs.c04 }}
"#};

const JAVASCRIPT_ACTION: &str = indoc! {r#"
    name: j
    description: d
    runs:
      using: node20
      main: index.js
      pre: pre.js
      pre-if: github.j01
      post: post.js
      post-if: github.j02(
"#};

const WHOLE_VALUE_WORKFLOW: &str = indoc! {r#"
    on: push
    concurrency: ${{ github.t01 }}
    jobs:
      whole:
        strategy: ${{ github.t02 }}
        runs-on: ${{ github.t03 }}
        container: ${{ github.t04 }}
        services: ${{ github.t05 }}
        environment: ${{ github.t06 }}
        env: ${{ github.t07 }}
        steps:
          - uses: ./x
            with: ${{ github.t08 }}
      parts:
        runs-on: [ubuntu-latest, '${{ github.t09 }}']
        strategy:
          matrix: ${{ github.t10 }}
        environment:
          name: production
          deployment: ${{ github.t11 }}
        concurrency:
          group: g
          queue: ${{ github.t12 }}
        container:
          image: node
          volumes: ['${{ github.t13 }}']
        services:
          ${{ github.t14 }}:
            image: redis
            entrypoint: ${{ github.t15 }}
            command: ${{ github.t16 }}
        defaults:
          run: ${{ github.t17 }}
        steps:
          - run: echo
            if: ''
      axes:
        strategy:
          matrix:
            os: ${{ github.t18 }}
            include: ['${{ github.t19 }}']
        runs-on: ubuntu-latest
        steps:
          - run: echo
"#};

fn project() -> Project {
    let mut builder = ProjectBuilder::new();
    for (name, text) in [
        ("workflow.yml", WORKFLOW),
        ("whole.yml", WHOLE_VALUE_WORKFLOW),
    ] {
        builder
            .add_document(
                name,
                text,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    for (name, text) in [
        ("composite/action.yml", COMPOSITE_ACTION),
        ("container/action.yml", CONTAINER_ACTION),
        ("javascript/action.yml", JAVASCRIPT_ACTION),
    ] {
        builder
            .add_document(
                name,
                text,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
    }
    builder.build()
}

const EXPECTED_OCCURRENCES: [(ExpressionSite, &str); 84] = [
    (ExpressionSite::WorkflowRunName, "github.s01"),
    (ExpressionSite::WorkflowEnvironmentVariables, "github.s04"),
    (ExpressionSite::WorkflowEnvironmentVariables, "github.s05"),
    (ExpressionSite::WorkflowConcurrency, "github.s06"),
    (ExpressionSite::WorkflowConcurrency, "github.s07"),
    (ExpressionSite::WorkflowCallInputDefault, "github.s02"),
    (ExpressionSite::WorkflowCallOutputValue, "github.s03"),
    (ExpressionSite::JobName, "github.s08"),
    (ExpressionSite::JobCondition, "github.s09"),
    (ExpressionSite::JobConcurrency, "github.s10"),
    (ExpressionSite::JobStrategy, "github.s11"),
    (ExpressionSite::JobStrategy, "github.s12"),
    (ExpressionSite::JobStrategy, "github.s13"),
    (ExpressionSite::JobStrategy, "github.s14"),
    (ExpressionSite::JobStrategy, "github.s15"),
    (ExpressionSite::JobStrategy, "github.s16"),
    (ExpressionSite::JobStrategy, "github.s17"),
    (ExpressionSite::JobRunsOn, "github.s18"),
    (ExpressionSite::JobRunsOn, "github.s19"),
    (ExpressionSite::JobTimeoutMinutes, "github.s20"),
    (ExpressionSite::JobCancelTimeoutMinutes, "github.s21"),
    (ExpressionSite::JobContinueOnError, "github.s22"),
    (ExpressionSite::JobContainer, "github.s23"),
    (
        ExpressionSite::JobContainerEnvironmentVariables,
        "github.s24",
    ),
    (ExpressionSite::JobContainer, "github.s25"),
    (ExpressionSite::JobContainerCredentials, "github.s26"),
    (ExpressionSite::JobContainerCredentials, "github.s27"),
    (ExpressionSite::JobServices, "github.s28"),
    (ExpressionSite::JobServiceEnvironmentVariables, "github.s29"),
    (ExpressionSite::JobServiceCredentials, "github.s30"),
    (ExpressionSite::JobEnvironmentVariables, "github.s31"),
    (ExpressionSite::JobEnvironmentVariables, "github.s47"),
    (ExpressionSite::JobDeploymentEnvironmentName, "github.s32"),
    (ExpressionSite::JobDeploymentEnvironmentUrl, "github.s33"),
    (ExpressionSite::JobOutputValue, "github.s34"),
    (ExpressionSite::JobDefaultsRun, "github.s35"),
    (ExpressionSite::JobSnapshotCondition, "github.s36"),
    (ExpressionSite::ReusableWorkflowCallInput, "github.s45"),
    (ExpressionSite::ReusableWorkflowCallSecret, "github.s46"),
    (ExpressionSite::WorkflowConcurrency, "github.t01"),
    (ExpressionSite::JobStrategy, "github.t02"),
    (ExpressionSite::JobRunsOn, "github.t03"),
    (ExpressionSite::JobContainer, "github.t04"),
    (ExpressionSite::JobServices, "github.t05"),
    (ExpressionSite::JobEnvironmentVariables, "github.t07"),
    (ExpressionSite::JobDeploymentEnvironment, "github.t06"),
    (ExpressionSite::JobConcurrency, "github.t12"),
    (ExpressionSite::JobStrategy, "github.t10"),
    (ExpressionSite::JobRunsOn, "github.t09"),
    (ExpressionSite::JobContainer, "github.t13"),
    (ExpressionSite::JobServices, "github.t14"),
    (ExpressionSite::JobServices, "github.t15"),
    (ExpressionSite::JobServices, "github.t16"),
    (ExpressionSite::JobDeploymentEnvironment, "github.t11"),
    (ExpressionSite::JobDefaultsRun, "github.t17"),
    (ExpressionSite::JobStrategy, "github.t18"),
    (ExpressionSite::JobStrategy, "github.t19"),
    (ExpressionSite::ActionInputDefault, "github.a01"),
    (ExpressionSite::ActionOutputValue, "github.a02"),
    (ExpressionSite::ContainerActionArgument, "inputs.c01"),
    (
        ExpressionSite::ContainerActionEnvironmentVariables,
        "inputs.c02",
    ),
    (ExpressionSite::ActionLifecycleCondition, "inputs.c03"),
    (ExpressionSite::ActionLifecycleCondition, "inputs.c04"),
    (ExpressionSite::ActionLifecycleCondition, "github.j01"),
    (ExpressionSite::ActionLifecycleCondition, "github.j02("),
    (ExpressionSite::JobStepName, "github.s37"),
    (ExpressionSite::JobStepContinueOnError, "github.s39"),
    (ExpressionSite::JobStepCondition, "github.s38"),
    (ExpressionSite::JobStepTimeoutMinutes, "github.s40"),
    (ExpressionSite::JobStepEnvironmentVariables, "github.s41"),
    (ExpressionSite::JobStepRunScript, "github.s43"),
    (ExpressionSite::JobStepWorkingDirectory, "github.s42"),
    (ExpressionSite::JobStepInputs, "github.s44"),
    (ExpressionSite::JobStepInputs, "github.t08"),
    (ExpressionSite::JobStepWaitTargets, "github.s48"),
    (ExpressionSite::JobStepCancelTarget, "github.s49"),
    (ExpressionSite::CompositeStepName, "github.a03"),
    (ExpressionSite::CompositeStepContinueOnError, "github.a05"),
    (ExpressionSite::CompositeStepCondition, "github.a04"),
    (
        ExpressionSite::CompositeStepEnvironmentVariables,
        "github.a06",
    ),
    (ExpressionSite::CompositeStepRunScript, "github.a09"),
    (ExpressionSite::CompositeStepWorkingDirectory, "github.a07"),
    (ExpressionSite::CompositeStepShell, "github.a08"),
    (ExpressionSite::CompositeStepInputs, "github.a10"),
];

#[test]
fn every_expression_site_of_workflows_and_manifests_is_collected() {
    let project = project();
    let expressions = TypedProjectExpressions::new(&project);
    let mut collected: Vec<(ExpressionSite, &str)> = expressions
        .expression_occurrences()
        .iter()
        .map(|occurrence| (occurrence.site, occurrence.expression.text.trim()))
        .collect();
    collected.sort_unstable();
    let mut expected = EXPECTED_OCCURRENCES.to_vec();
    expected.sort_unstable();
    similar_asserts::assert_eq!(actual: collected, expected: expected);
    let placement_of = |text: &str| {
        expressions
            .expression_occurrences()
            .iter()
            .find(|occurrence| occurrence.expression.text.trim() == text)
            .map(|occurrence| occurrence.placement)
    };
    similar_asserts::assert_eq!(
        actual: placement_of("github.s05"),
        expected: Some(ExpressionPlacement::MappingKey)
    );
    similar_asserts::assert_eq!(
        actual: placement_of("github.t14"),
        expected: Some(ExpressionPlacement::MappingKey)
    );
    similar_asserts::assert_eq!(
        actual: placement_of("github.s09"),
        expected: Some(ExpressionPlacement::ImplicitCondition)
    );
    similar_asserts::assert_eq!(
        actual: placement_of("github.s31"),
        expected: Some(ExpressionPlacement::PartOfInterpolatedText)
    );
    similar_asserts::assert_eq!(
        actual: placement_of("github.s47"),
        expected: Some(ExpressionPlacement::InsertedMappingValue)
    );
    let conditions: Vec<ExpressionSite> = expressions
        .condition_occurrences()
        .iter()
        .map(|occurrence| occurrence.site)
        .collect();
    similar_asserts::assert_eq!(
        actual: conditions,
        expected: [
            ExpressionSite::JobCondition,
            ExpressionSite::JobSnapshotCondition,
            ExpressionSite::ActionLifecycleCondition,
            ExpressionSite::ActionLifecycleCondition,
            ExpressionSite::ActionLifecycleCondition,
            ExpressionSite::ActionLifecycleCondition,
            ExpressionSite::JobStepCondition,
            ExpressionSite::JobStepCondition,
            ExpressionSite::CompositeStepCondition,
        ]
    );
    let not_analyzed: Vec<&str> = expressions
        .expression_occurrences()
        .iter()
        .filter(|occurrence| {
            occurrence.meaning == ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors
        })
        .map(|occurrence| occurrence.expression.text.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: not_analyzed, expected: ["github.j02("]);
}
