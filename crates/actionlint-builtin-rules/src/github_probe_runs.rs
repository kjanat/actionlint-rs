use actionlint_rule_api::{GithubProbeMeasurement, GithubProbeOutcome, GithubProbePush};

const YAML_SERVICE_PARSER_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "2c1224374f02a962afccc78042d8d9202dcb4f56",
};

const LOAD_TIME_RULES_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "6ad04fd3029d3a201316d75bcc1b29c97090be86",
};

const ANCHORS_AND_EVENTS_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "89893ca3b7ac44c77e6cedc3d1f95b98b90e6c7a",
};

const LOAD_TIME_VALUES_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "2a070a00d9f72aa65865364c451cd61f2761bbf2",
};

const FIRST_GO_COMPARISON_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "d5f3e0df18c13c7219f7bcbe649f7ab223dd0c2e",
};

const THIRD_GO_COMPARISON_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "84cdb1bc0eac4c2c31a6bd154bfd6fda2cc127fd",
};

const SECOND_INPUT_DEFAULT_ORDER_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "296d47b3499ddb6cd7ae144d87998a13aced184d",
};

const FIRST_REUSABLE_WORKFLOW_REFERENCE_PREFIX_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "6ff81671e1f889d7e93da58d7d537648ad072c59",
};

const SECOND_REUSABLE_WORKFLOW_REFERENCE_PREFIX_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "614a39503c63ffbfa1e57c617aa0ad09ad0e9914",
};

const YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "8a55014481d9d558cb2a8e447f85598b7ec291eb",
};

const REUSABLE_WORKFLOW_NESTED_DIRECTORY_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "ab3db0e6e2f4a309fc7164fcb56e2634ff39feed",
};

const REUSABLE_WORKFLOW_CALLS_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "b8b4ea1051569d9e5c3905215f5d4342c7aaa678",
};

const REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5",
};

const REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "a9bd6a0df1f467b141110aa8d1d9a2968ce88e19",
};

const REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT_PROBE_PUSH: GithubProbePush =
    GithubProbePush {
        repository: "kjanat/action-ref-lab",
        commit: "3ae08ade2d1417f35e3a02b9b28a6f1c61ba1d1a",
    };

const WORKFLOW_CALL_QUOTED_DEFAULT_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "eefba0a5943a24565a450baa74a961efada53c18",
};

const RUN_EFFECT_EVIDENCE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "37da505e99ff57f612573a2c68340f8b2b46a661",
};

const EVENT_KEYS_AND_CACHE_MODE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "e9b80ecbef6cbb790da4c8463045260d35ce9534",
};

const FIRST_INPUT_DEFAULT_ORDER_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "e5d324183b4376aea15bb68a6114701164723a64",
};

const EVENT_NAME_CASE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/actionlint-rs",
    commit: "371c69529c46a127e998f5f6ba67954cfaaf99d8",
};

const ANNOTATION_COLUMNS_ON_SEVERAL_LINES_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "63702138fc3f12725e21086b83f6cbda316e4671",
};

const ANNOTATION_WORDING_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "8f4ef58bc27881963e19bb5eb1a69694a7110667",
};

const ANNOTATION_COUNT_LIMITS_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "55d0179fc75a01f9e2dfdd0e074ccd1097e091fa",
};

const WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "2dc393c306c24ac384052f4c22e69f0c7faaad37",
};

pub(crate) const TAB_AFTER_SEQUENCE_DASH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-tab-after-sequence-dash.yml",
        48019649927,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const TAB_BEFORE_COMMENT_LINE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-tab-before-comment-line.yml",
        48019651497,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const UNKNOWN_DIRECTIVE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    YAML_SERVICE_PARSER_PROBE_PUSH,
    ".github/workflows/probe-unknown-directive.yml",
    48019653240,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const COLON_AT_FLOW_PLAIN_SCALAR_START_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-colon-at-flow-plain-scalar-start.yml",
        48019658362,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const ANCHOR_NAME_WITH_DOT_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    YAML_SERVICE_PARSER_PROBE_PUSH,
    ".github/workflows/probe-anchor-name-with-dot.yml",
    48019660485,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const ANCHOR_NAME_WITH_PLUS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK_PROBE_PUSH,
    ".github/workflows/probe-anchor-name-with-plus.yml",
    48310606447,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

const BYTE_ORDER_MARK_BEFORE_THE_FIRST_KEY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_ANCHOR_PLUS_AND_BYTE_ORDER_MARK_PROBE_PUSH,
        ".github/workflows/probe-byte-order-mark-before-the-first-key.yml",
        48310609151,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const ESCAPED_SLASH_IN_DOUBLE_QUOTES_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-escaped-slash-in-double-quotes.yml",
        48019662883,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const LEADING_DOCUMENT_END_MARKER_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-leading-document-end-marker.yml",
        48019664823,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const UNKNOWN_KEY_AT_WORKFLOW_ROOT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-unknown-key-at-workflow-root.yml",
        48019666809,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const YAML_VERSION_1_2_DIRECTIVE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-yaml-version-1-2-directive.yml",
        48019668652,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const BLOCK_SCALAR_INDENTATION_ZERO_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-block-scalar-indentation-zero.yml",
        48019670677,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const FLOW_IMPLICIT_KEY_SPANNING_LINES_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-flow-implicit-key-spanning-lines.yml",
        48019672422,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const QUESTION_MARK_IN_FLOW_PLAIN_SCALAR_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        YAML_SERVICE_PARSER_PROBE_PUSH,
        ".github/workflows/probe-question-mark-in-flow-plain-scalar.yml",
        48019674535,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const DUPLICATE_STEP_ID_IGNORING_CASE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_RULES_PROBE_PUSH,
        ".github/workflows/probe-duplicate-step-id-ignoring-case.yml",
        48044186240,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_ID_WITH_DOUBLE_UNDERSCORE_PREFIX_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_RULES_PROBE_PUSH,
        ".github/workflows/probe-job-id-with-double-underscore-prefix.yml",
        48044188839,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_CONTAINER_WITHOUT_IMAGE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_RULES_PROBE_PUSH,
        ".github/workflows/probe-job-container-without-image.yml",
        48044191166,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_ID_OF_100_CHARACTERS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_RULES_PROBE_PUSH,
        ".github/workflows/probe-job-id-of-100-characters.yml",
        48044193334,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const SERVICE_WITHOUT_IMAGE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    LOAD_TIME_RULES_PROBE_PUSH,
    ".github/workflows/probe-service-without-image.yml",
    48044195192,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const ALIAS_TO_SCALAR_WHERE_MAPPING_IS_EXPECTED_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ANCHORS_AND_EVENTS_PROBE_PUSH,
        ".github/workflows/probe-alias-to-scalar-where-mapping-is-expected.yml",
        48073715479,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const EVENT_NAME_TWICE_IGNORING_CASE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ANCHORS_AND_EVENTS_PROBE_PUSH,
        ".github/workflows/probe-event-name-twice-ignoring-case.yml",
        48073717966,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const RECURSIVE_ALIAS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    ANCHORS_AND_EVENTS_PROBE_PUSH,
    ".github/workflows/probe-recursive-alias.yml",
    48073720706,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const SCHEDULE_ENTRY_WITHOUT_CRON_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ANCHORS_AND_EVENTS_PROBE_PUSH,
        ".github/workflows/probe-schedule-entry-without-cron.yml",
        48073722991,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const SCHEDULE_WITH_NULL_VALUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ANCHORS_AND_EVENTS_PROBE_PUSH,
        ".github/workflows/probe-schedule-with-null-value.yml",
        48073725270,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const STEP_KEY_IN_UPPER_CASE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    ANCHORS_AND_EVENTS_PROBE_PUSH,
    ".github/workflows/probe-step-key-in-upper-case.yml",
    48073727467,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const UNDEFINED_ALIAS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    ANCHORS_AND_EVENTS_PROBE_PUSH,
    ".github/workflows/probe-undefined-alias.yml",
    48073730015,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const UNKNOWN_EVENT_NAME_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    ANCHORS_AND_EVENTS_PROBE_PUSH,
    ".github/workflows/probe-unknown-event-name.yml",
    48073732124,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const MATRIX_WITH_EMPTY_INCLUDE_ONLY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-matrix-with-empty-include-only.yml",
        48074511989,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_CONTAINER_WITH_EMPTY_IMAGE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-job-container-with-empty-image.yml",
        48074515582,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_PERMISSIONS_NULL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    LOAD_TIME_VALUES_PROBE_PUSH,
    ".github/workflows/probe-job-permissions-null.yml",
    48074518610,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-reusable-workflow-outside-workflows-directory.yml",
        48074520600,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const UNKNOWN_EVENT_NAME_IN_SEQUENCE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-unknown-event-name-in-sequence.yml",
        48074522947,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const UNKNOWN_EVENT_NAME_AS_STRING_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-unknown-event-name-as-string.yml",
        48074525563,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MATRIX_VECTOR_WITHOUT_VALUES_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-matrix-vector-without-values.yml",
        48074527841,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_PERMISSIONS_WRITE_STRING_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-job-permissions-write-string.yml",
        48074533405,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const WAIT_ALL_FALSE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    LOAD_TIME_VALUES_PROBE_PUSH,
    ".github/workflows/probe-wait-all-false.yml",
    48074536101,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const SCHEDULE_WITH_UNKNOWN_TIMEZONE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-schedule-with-unknown-timezone.yml",
        48074538802,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const EXPRESSION_IN_BACKGROUND_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        FIRST_GO_COMPARISON_PROBE_PUSH,
        ".github/workflows/probe-expression-in-background.yml",
        48078554717,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        FIRST_GO_COMPARISON_PROBE_PUSH,
        ".github/workflows/probe-concurrency-queue-max-with-cancel-in-progress.yml",
        48078557610,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_USES_EXISTING_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE:
    GithubProbeMeasurement = GithubProbeMeasurement::new(
    THIRD_GO_COMPARISON_PROBE_PUSH,
    ".github/workflows/probe-job-uses-existing-workflow-outside-workflows-directory.yml",
    48080432404,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const EMPTY_SCHEDULE_SEQUENCE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        THIRD_GO_COMPARISON_PROBE_PUSH,
        ".github/workflows/probe-empty-schedule-sequence.yml",
        48080438051,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const EMPTY_WORKFLOWS_FILTER_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    THIRD_GO_COMPARISON_PROBE_PUSH,
    ".github/workflows/probe-empty-workflows-filter.yml",
    48080440478,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const SNAPSHOT_VERSION_WITH_UNCLOSED_CHARACTER_CLASS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        THIRD_GO_COMPARISON_PROBE_PUSH,
        ".github/workflows/probe-snapshot-version-with-unclosed-class.yml",
        48080435116,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const NUMBER_INPUT_DEFAULT_IS_A_STRING_LITERAL_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        SECOND_INPUT_DEFAULT_ORDER_PROBE_PUSH,
        ".github/workflows/probe-number-input-default-is-a-string-literal.yml",
        48099231498,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const BOOLEAN_INPUT_DEFAULT_IS_A_STRING_LITERAL_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        SECOND_INPUT_DEFAULT_ORDER_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-default-is-a-string-literal.yml",
        48099231572,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const DOLLAR_OUTSIDE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    FIRST_REUSABLE_WORKFLOW_REFERENCE_PREFIX_PROBE_PUSH,
    ".github/workflows/probe-dollar-outside.yml",
    48115331376,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const DOT_OUTSIDE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    FIRST_REUSABLE_WORKFLOW_REFERENCE_PREFIX_PROBE_PUSH,
    ".github/workflows/probe-dot-outside.yml",
    48115334632,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const JOB_USES_DOLLAR_SLASH_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE:
    GithubProbeMeasurement = GithubProbeMeasurement::new(
    SECOND_REUSABLE_WORKFLOW_REFERENCE_PREFIX_PROBE_PUSH,
    ".github/workflows/probe-job-uses-dollar-slash-workflow-outside-workflows-directory.yml",
    48115394330,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const DOT_NESTED_DIRECTORY_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    REUSABLE_WORKFLOW_NESTED_DIRECTORY_PROBE_PUSH,
    ".github/workflows/probe-dot-nested-directory.yml",
    48116197570,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const DOLLAR_NESTED_DIRECTORY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_NESTED_DIRECTORY_PROBE_PUSH,
        ".github/workflows/probe-dollar-nested-directory.yml",
        48116199801,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CALL_CYCLE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
    ".github/workflows/probe-call-cycle.yml",
    48126720990,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const NULL_VALUE_FOR_NUMBER_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-null-value-for-number-input.yml",
        48126721104,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const BOOLEAN_INPUT_GIVEN_YES_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-given-yes.yml",
        48126721185,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const BOOLEAN_INPUT_GIVEN_A_QUOTED_WORD_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-given-a-quoted-word.yml",
        48126721506,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const PERMISSIONS_THROUGH_INTERMEDIATE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-permissions-through-intermediate.yml",
        48126721520,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const NUMBER_INPUT_GIVEN_A_WORD_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-a-word.yml",
        48126721576,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const NULL_VALUE_FOR_BOOLEAN_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-null-value-for-boolean-input.yml",
        48126721605,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const CALL_OF_A_PUSH_ONLY_WORKFLOW_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-call-of-a-push-only-workflow.yml",
        48144513713,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CALL_OF_A_MISSING_WORKFLOW_FILE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-call-of-a-missing-workflow-file.yml",
        48144513722,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const BOOLEAN_INPUT_GIVEN_QUOTED_TRUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-given-quoted-true.yml",
        48144514075,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const NUMBER_INPUT_GIVEN_EXPRESSION_TRUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-expression-true.yml",
        48144514122,
        GithubProbeOutcome::RunFailedBeforeAnyJobRan,
    );

pub(crate) const NUMBER_INPUT_GIVEN_EXPRESSION_STRING_FIVE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-expression-string-five.yml",
        48144514152,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const BOOLEAN_INPUT_GIVEN_EXPRESSION_STRING_TRUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-given-expression-string-true.yml",
        48144514215,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const NUMBER_INPUT_GIVEN_QUOTED_FIVE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-quoted-five.yml",
        48144514241,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const BOOLEAN_INPUT_GIVEN_EXPRESSION_ONE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-given-expression-one.yml",
        48144514272,
        GithubProbeOutcome::RunFailedBeforeAnyJobRan,
    );

pub(crate) const NUMBER_INPUT_GIVEN_A_FORMATTED_WORD_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-a-formatted-word.yml",
        48144514285,
        GithubProbeOutcome::RunFailedBeforeAnyJobRan,
    );

pub(crate) const CHAIN_OF_FIFTY_WORKFLOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBE_PUSH,
        ".github/workflows/probe-chain-of-fifty-workflows.yml",
        48144891064,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CHAIN_OF_TWENTY_WORKFLOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBE_PUSH,
        ".github/workflows/probe-chain-of-twenty-workflows.yml",
        48144891077,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CHAIN_OF_TWELVE_WORKFLOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CHAIN_DEPTH_PROBE_PUSH,
        ".github/workflows/probe-chain-of-twelve-workflows.yml",
        48144891352,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const NUMBER_INPUT_GIVEN_GITHUB_RUN_NUMBER_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-github-run-number.yml",
        48147929962,
        GithubProbeOutcome::RunFailedBeforeAnyJobRan,
    );

pub(crate) const NUMBER_INPUT_DEFAULT_IS_A_QUOTED_FIVE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        WORKFLOW_CALL_QUOTED_DEFAULT_PROBE_PUSH,
        ".github/workflows/probe-number-input-default-is-a-quoted-five.yml",
        48149228044,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const BOOLEAN_INPUT_DEFAULT_IS_A_QUOTED_TRUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        WORKFLOW_CALL_QUOTED_DEFAULT_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-default-is-a-quoted-true.yml",
        48149228053,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const FILTER_PATTERN_UNTERMINATED_CHARACTER_CLASS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-unterminated-character-class.yml",
        48170395248,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const WAIT_INSIDE_PARALLEL_GROUP_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-wait-inside-parallel-group.yml",
        48170398020,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const WAIT_ON_UNKNOWN_STEP_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-wait-on-unknown-step.yml",
    48170400918,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const FILTER_PATTERN_EMPTY_CHARACTER_CLASS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-empty-character-class.yml",
        48170403479,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const STEP_WITH_RUN_AND_USES_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-step-with-run-and-uses.yml",
    48170406023,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const WAIT_ON_ITSELF_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-wait-on-itself.yml",
    48170408150,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const STEP_WITHOUT_RUN_OR_USES_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-step-without-run-or-uses.yml",
        48170410915,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CRON_STEP_SIZE_ZERO_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-cron-step-size-zero.yml",
    48170413174,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const FILTER_PATTERN_PLUS_AFTER_WILDCARD_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-plus-after-wildcard.yml",
        48170415284,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const FILTER_PATTERN_UNDERSCORE_IN_CHARACTER_CLASS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-underscore-in-character-class.yml",
        48170417284,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const NESTED_PARALLEL_GROUP_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-nested-parallel-group.yml",
    48170419720,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const UNAVAILABLE_FUNCTION_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-unavailable-function.yml",
    48170422742,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const CRON_WITH_SIX_FIELDS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-cron-with-six-fields.yml",
    48170426153,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const CANCEL_INSIDE_PARALLEL_GROUP_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-cancel-inside-parallel-group.yml",
        48170429597,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CRON_MINUTE_OUT_OF_RANGE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-cron-minute-out-of-range.yml",
        48170432262,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CRON_UNKNOWN_MONTH_NAME_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-cron-unknown-month-name.yml",
        48170435222,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const RUNNER_GROUP_WITH_UNKNOWN_PREFIX_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-runner-group-with-unknown-prefix.yml",
        48170437825,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const RUNNER_GROUP_WITHOUT_NAME_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-runner-group-without-name.yml",
        48170439944,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const WAIT_ON_RESERVED_STEP_ID_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-wait-on-reserved-step-id.yml",
        48170441885,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const UNKNOWN_PERMISSION_SCOPE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-unknown-permission-scope.yml",
        48170443958,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const UNAVAILABLE_CONTEXT_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-unavailable-context.yml",
    48170446520,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const FILTER_PATTERN_RANGE_WITHOUT_END_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-range-without-end.yml",
        48170449408,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const PERMISSION_LEVEL_ADMIN_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-permission-level-admin.yml",
    48170452539,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const REUSABLE_WORKFLOW_NOT_A_YAML_FILE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-reusable-workflow-not-a-yaml-file.yml",
        48170455595,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CRON_RANGE_STARTS_AFTER_END_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-cron-range-starts-after-end.yml",
        48170458367,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const CRON_WITH_FOUR_FIELDS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-cron-with-four-fields.yml",
    48170461049,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const FILTER_PATTERN_QUESTION_MARK_AFTER_WILDCARD_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-question-mark-after-wildcard.yml",
        48170463521,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_WITH_EMPTY_STEPS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-job-with-empty-steps.yml",
    48170466501,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const UNKNOWN_VARIABLE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-unknown-variable.yml",
    48170468823,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const FILTER_PATTERN_RANGE_OF_LETTER_AND_DIGIT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-range-of-letter-and-digit.yml",
        48170471011,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const FILTER_PATTERN_REVERSED_RANGE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-filter-pattern-reversed-range.yml",
        48170473061,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_WITHOUT_STEPS_KEY_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-job-without-steps-key.yml",
    48170475412,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const MODELS_PERMISSION_WRITE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-models-permission-write.yml",
        48170477815,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const DOCKER_STEP_ON_MACOS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-docker-step-on-macos.yml",
    48170481700,
    GithubProbeOutcome::StepFailed,
)
.with_github_message("Value cannot be null. (Parameter 'container')");

pub(crate) const EMPTY_ACTION_MANIFEST_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-empty-action-manifest.yml",
    48170481751,
    GithubProbeOutcome::StepFailed,
)
.with_github_message(
    "/home/runner/work/action-ref-lab/action-ref-lab/./.github/workflows/probe-empty-action-manifest-action/action.yml: Expected document start parse event",
);

pub(crate) const WRONG_INPUT_TYPE_CALL_IN_SKIPPED_JOB_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-wrong-input-type-call-in-skipped-job.yml",
        48170481755,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const SECRET_NOT_DECLARED_BY_WORKFLOW_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-secret-not-declared-by-workflow.yml",
        48170481765,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const EXECUTION_FILE_MISSING_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-execution-file-missing.yml",
    48170481885,
    GithubProbeOutcome::StepFailed,
)
.with_github_message(
    "File not found: '/home/runner/work/action-ref-lab/action-ref-lab/./.github/workflows/probe-execution-file-missing-action/missing.js'",
);

pub(crate) const WRONG_INPUT_TYPE_CALL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-wrong-input-type-call.yml",
    48170481886,
    GithubProbeOutcome::RunFailedAtStartup,
);

pub(crate) const DOCKER_ACTION_CALL_ON_UBUNTU_SLIM_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-docker-action-call-on-ubuntu-slim.yml",
        48170481891,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("Docker pull failed with exit code 1");

pub(crate) const JOB_CONTAINER_ON_MACOS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-job-container-on-macos.yml",
        48170481907,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("docker: command not found");

pub(crate) const FORMAT_PLACEHOLDER_WITHOUT_CLOSING_BRACE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-format-placeholder-without-closing-brace.yml",
        48170482015,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message(
        "The template is not valid. .github/workflows/probe-format-placeholder-without-closing-brace.yml (Line: 11, Col: 14): The following format string is invalid: {0",
    );

pub(crate) const SCRIPT_WITHOUT_EXECUTABLE_BIT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-script-without-executable-bit.yml",
        48170482060,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("Process completed with exit code 126.");

pub(crate) const JOB_CONTAINER_ON_WINDOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-job-container-on-windows.yml",
        48170482065,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Container operations are only supported on Linux runners");

pub(crate) const SERVICE_CONTAINER_ON_WINDOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-service-container-on-windows.yml",
        48170482072,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Container operations are only supported on Linux runners");

pub(crate) const REQUIRED_SECRET_NOT_SUPPLIED_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-required-secret-not-supplied.yml",
        48170482082,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const REQUIRED_INPUT_NOT_SUPPLIED_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-required-input-not-supplied.yml",
        48170482094,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const DOCKER_STEP_ON_WINDOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-docker-step-on-windows.yml",
        48170482143,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("Value cannot be null. (Parameter 'container')");

pub(crate) const INPUT_NOT_DECLARED_BY_WORKFLOW_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-input-not-declared-by-workflow.yml",
        48170482531,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const DOCKER_ACTION_CALL_ON_WINDOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-docker-action-call-on-windows.yml",
        48170482662,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("Value cannot be null. (Parameter 'container')");

pub(crate) const INVALID_JSON_ARGUMENT_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    RUN_EFFECT_EVIDENCE_PROBE_PUSH,
    ".github/workflows/probe-invalid-json-argument.yml",
    48170482751,
    GithubProbeOutcome::StepFailed,
)
.with_github_message(
    "The template is not valid. .github/workflows/probe-invalid-json-argument.yml (Line: 11, Col: 14): Error reading JObject from JsonReader. Path '', line 1, position 1.",
);

pub(crate) const CHOICE_INPUT_WITH_EMPTY_OPTIONS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-choice-input-with-empty-options.yml",
        48074543043,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const NUMBER_INPUT_GIVEN_FIVE_POINT_FIVE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-five-point-five.yml",
        48144514489,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const INPUT_DEFAULT_READS_A_LATER_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        FIRST_INPUT_DEFAULT_ORDER_PROBE_PUSH,
        ".github/workflows/probe-input-default-reads-a-later-input.yml",
        48098935442,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const INPUT_DEFAULT_READS_ITSELF_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        FIRST_INPUT_DEFAULT_ORDER_PROBE_PUSH,
        ".github/workflows/probe-input-default-reads-itself.yml",
        48098935325,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const CHAIN_OF_ELEVEN_WORKFLOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-chain-of-eleven-workflows.yml",
        48144514975,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const NULL_LITERAL_FOR_STRING_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-null-literal-for-string-input.yml",
        48126721239,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const TILDE_FOR_STRING_INPUT_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
    ".github/workflows/probe-tilde-for-string-input.yml",
    48126721445,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const NULL_VALUE_FOR_STRING_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALLS_PROBE_PUSH,
        ".github/workflows/probe-null-value-for-string-input.yml",
        48126721106,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const STRING_INPUT_GIVEN_EXPRESSION_FIVE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-string-input-given-expression-five.yml",
        48144514188,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const STRING_INPUT_GIVEN_EXPRESSION_TRUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CALL_REQUIREMENTS_PROBE_PUSH,
        ".github/workflows/probe-string-input-given-expression-true.yml",
        48144514176,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const NUMBER_INPUT_GIVEN_FROM_JSON_OF_GITHUB_RUN_NUMBER_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        REUSABLE_WORKFLOW_CONTEXT_STRING_FOR_NUMBER_INPUT_PROBE_PUSH,
        ".github/workflows/probe-number-input-given-from-json-of-github-run-number.yml",
        48147929923,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const BACKGROUND_INSIDE_PARALLEL_GROUP_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-background-inside-parallel-group.yml",
        48170481975,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const BOOLEAN_INPUT_DEFAULT_FROM_A_STRING_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        FIRST_INPUT_DEFAULT_ORDER_PROBE_PUSH,
        ".github/workflows/probe-boolean-input-default-from-a-string-input.yml",
        48098935433,
        GithubProbeOutcome::RunFailedBeforeAnyJobRan,
    );

pub(crate) const DOLLAR_INSIDE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    FIRST_REUSABLE_WORKFLOW_REFERENCE_PREFIX_PROBE_PUSH,
    ".github/workflows/probe-dollar-inside.yml",
    48115337569,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const CONTAINER_CREDENTIALS_WITH_USERNAME_ONLY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOAD_TIME_VALUES_PROBE_PUSH,
        ".github/workflows/probe-container-credentials-with-username-only.yml",
        48074542895,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const EMPTY_RUNS_ON_SEQUENCE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    LOAD_TIME_VALUES_PROBE_PUSH,
    ".github/workflows/probe-empty-runs-on-sequence.yml",
    48074542907,
    GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner,
);

pub(crate) const INVALID_CONTAINER_IMAGE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-invalid-container-image.yml",
        48170481954,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const BARE_EXCLAMATION_TAG_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    YAML_SERVICE_PARSER_PROBE_PUSH,
    ".github/workflows/probe-bare-exclamation-tag.yml",
    48019676893,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const JOB_CONTAINER_EMPTY_STRING_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        THIRD_GO_COMPARISON_PROBE_PUSH,
        ".github/workflows/probe-job-container-empty-string.yml",
        48080443371,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const WAIT_WITH_EXPRESSION_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    LOAD_TIME_VALUES_PROBE_PUSH,
    ".github/workflows/probe-wait-with-expression.yml",
    48074542905,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const EXPRESSION_IN_CANCEL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    THIRD_GO_COMPARISON_PROBE_PUSH,
    ".github/workflows/probe-expression-in-cancel.yml",
    48080443480,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const EVENT_NAME_IN_UPPER_CASE_IN_SEQUENCE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EVENT_NAME_CASE_PROBE_PUSH,
        ".github/workflows/probe-event-name-in-upper-case-in-sequence.yml",
        48079100282,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const ANNOTATION_COLUMNS_ON_SEVERAL_LINES_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ANNOTATION_COLUMNS_ON_SEVERAL_LINES_PROBE_PUSH,
        ".github/workflows/probe-annotation-columns-on-several-lines.yml",
        48191367214,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const ANNOTATION_WORDING_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    ANNOTATION_WORDING_PROBE_PUSH,
    ".github/workflows/probe-annotation-wording.yml",
    48191886103,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBE_PUSH,
        ".github/workflows/probe-workflow-env-in-a-called-workflow.yml",
        48316837617,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const ANNOTATION_COUNT_LIMITS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ANNOTATION_COUNT_LIMITS_PROBE_PUSH,
        ".github/workflows/probe-annotation-count-limits.yml",
        48278826144,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const USES_WITH_SPACES_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    EVENT_KEYS_AND_CACHE_MODE_PROBE_PUSH,
    ".github/workflows/probe-uses-with-spaces.yml",
    48015369409,
    GithubProbeOutcome::JobFailedBeforeItsSteps,
)
.with_github_message(
    "Unable to resolve action org with space/repo with space, repository not found",
);

const INVALID_SHELL_OPTION_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "34d38d1d9b15e311ff64f16efe66ae1a2c1cc945",
};

pub(crate) const BASH_SET_OPTION_VALUE_WITH_DASH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INVALID_SHELL_OPTION_PROBE_PUSH,
        ".github/workflows/probe-bash-set-option-value-with-dash.yml",
        48307322294,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("/usr/bin/bash: line 0: /usr/bin/bash: -pipefail: invalid option name");

pub(crate) const BASH_SET_OPTION_VALUE_WITH_DASH_IN_DEFAULTS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INVALID_SHELL_OPTION_PROBE_PUSH,
        ".github/workflows/probe-bash-set-option-value-with-dash-in-defaults.yml",
        48307322343,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("/usr/bin/bash: line 0: /usr/bin/bash: -pipefail: invalid option name");

pub(crate) const BASH_UNKNOWN_LONG_OPTION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INVALID_SHELL_OPTION_PROBE_PUSH,
        ".github/workflows/probe-bash-unknown-long-option.yml",
        48307322201,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("/usr/bin/bash: --frobnicate: invalid option");

pub(crate) const BASH_UNKNOWN_SHORT_OPTION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INVALID_SHELL_OPTION_PROBE_PUSH,
        ".github/workflows/probe-bash-unknown-short-option.yml",
        48307322284,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("/usr/bin/bash: -z: invalid option");

pub(crate) const BASH_UNKNOWN_SHOPT_OPTION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INVALID_SHELL_OPTION_PROBE_PUSH,
        ".github/workflows/probe-bash-unknown-shopt-option.yml",
        48307322276,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("/usr/bin/bash: line 0: extglobb: invalid shell option name");

pub(crate) const BASH_LONG_OPTION_AFTER_SHORT_OPTION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INVALID_SHELL_OPTION_PROBE_PUSH,
        ".github/workflows/probe-bash-long-option-after-short-option.yml",
        48307322249,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("/usr/bin/bash: --: invalid option");

pub(crate) const BASH_VALID_OPTIONS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    INVALID_SHELL_OPTION_PROBE_PUSH,
    ".github/workflows/probe-bash-valid-options.yml",
    48307322250,
    GithubProbeOutcome::WorkflowRan,
);

const EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "4e23ce226e4a1c6e2011243fa57effbab7fa0343",
};

const UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "d63fb2e4259eaf504983895080cb25a1c96ecb88",
};

const JOB_USES_FORM_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "5a0937361986db6d95f8535a5da5e7c0fca2a981",
};

pub(crate) const EXPRESSION_AS_DEFAULTS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
    ".github/workflows/probe-expression-as-defaults.yml",
    48312775335,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const EXPRESSION_AS_EVENT_CONFIGURATION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
        ".github/workflows/probe-expression-as-event-configuration.yml",
        48312757284,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const EXPRESSION_AS_JOB_OUTPUTS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
        ".github/workflows/probe-expression-as-job-outputs.yml",
        48312760541,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const EXPRESSION_AS_JOB_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
    ".github/workflows/probe-expression-as-job.yml",
    48312763471,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const EXPRESSION_AS_SCHEDULE_ENTRY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
        ".github/workflows/probe-expression-as-schedule-entry.yml",
        48312765860,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const EXPRESSION_AS_STEP_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
    ".github/workflows/probe-expression-as-step.yml",
    48312768009,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const EXPRESSION_AS_WORKFLOW_DISPATCH_INPUT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
        ".github/workflows/probe-expression-as-workflow-dispatch-input.yml",
        48312770602,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const STRING_AS_EVENT_CONFIGURATION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EXPRESSION_IN_STRUCTURAL_POSITION_PROBE_PUSH,
        ".github/workflows/probe-string-as-event-configuration.yml",
        48312773149,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const COLON_IN_REPOSITORY_PATH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH,
        ".github/workflows/probe-uses-colon-in-repository-path.yml",
        48312792220,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Unable to resolve action own:er/repo, repository not found");

pub(crate) const DOT_SEGMENT_IN_REPOSITORY_PATH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH,
        ".github/workflows/probe-uses-dot-segment-in-repository-path.yml",
        48312792372,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Unable to resolve action actions/.., repository not found");

pub(crate) const WHITESPACE_IN_GIT_REF_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH,
    ".github/workflows/probe-uses-whitespace-in-git-ref.yml",
    48312792196,
    GithubProbeOutcome::JobFailedBeforeItsSteps,
)
.with_github_message(
    "Unable to resolve action `actions/checkout@v4 x`, unable to find version `v4 x`",
);

pub(crate) const STEP_USES_BUILTIN_NAME_WITH_REF_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH,
        ".github/workflows/probe-step-uses-builtin-name-with-ref.yml",
        48312792227,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Unable to resolve action builtin:actions/checkout, repository not found");

pub(crate) const STEP_USES_BUILTIN_NAME_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH,
    ".github/workflows/probe-step-uses-builtin-name.yml",
    48312788730,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const STEP_USES_PATH_LEAVING_THE_REPOSITORY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        UNRESOLVABLE_REPOSITORY_REFERENCE_PROBE_PUSH,
        ".github/workflows/probe-step-uses-path-leaving-the-repository.yml",
        48312792283,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message(
        "Can't find 'action.yml', 'action.yaml' or 'Dockerfile' under '/home/runner/work/action-ref-lab/outside'. Did you forget to run actions/checkout before running your local action?",
    );

pub(crate) const JOB_USES_CONTAINER_IMAGE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        JOB_USES_FORM_PROBE_PUSH,
        ".github/workflows/probe-job-uses-container-image.yml",
        48312820591,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const JOB_USES_BUILTIN_NAME_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    JOB_USES_FORM_PROBE_PUSH,
    ".github/workflows/probe-job-uses-builtin-name.yml",
    48312818464,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const JOB_USES_WHITESPACE_IN_REPOSITORY_PATH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        JOB_USES_FORM_PROBE_PUSH,
        ".github/workflows/probe-job-uses-whitespace-in-repository-path.yml",
        48312822488,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

const SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "16d9bdc955c4694dee596145932b675e384a6517",
};

pub(crate) const SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY_PROBE_PUSH,
        ".github/workflows/probe-symbolic-link.yml",
        48313702754,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const DOCKER_ACTION_CALL_IN_SKIPPED_JOB_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-docker-action-call-in-skipped-job.yml",
        48170482504,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const DOCKER_ACTION_CALL_IN_SKIPPED_STEP_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        RUN_EFFECT_EVIDENCE_PROBE_PUSH,
        ".github/workflows/probe-docker-action-call-in-skipped-step.yml",
        48170482314,
        GithubProbeOutcome::WorkflowRan,
    );

const SHELL_OPTION_WITHOUT_ITS_VALUE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "10e6465a909a248d9e2a9d3f0be06b81b05dc450",
};

pub(crate) const BASH_SET_OPTION_AFTER_THE_SCRIPT_PATH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        SHELL_OPTION_WITHOUT_ITS_VALUE_PROBE_PUSH,
        ".github/workflows/probe-bash-set-option-after-the-script-path.yml",
        48315174988,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const BASH_SCRIPT_PATH_AS_SET_OPTION_VALUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        SHELL_OPTION_WITHOUT_ITS_VALUE_PROBE_PUSH,
        ".github/workflows/probe-bash-script-path-as-set-option-value.yml",
        48315174975,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("invalid option name");

const GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "710867e949c53a4be9422d90a302bf08f3f1f057",
};

pub(crate) const MAX_PARALLEL_ABOVE_32_BITS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-above-32-bits.yml",
        48311689649,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MAX_PARALLEL_HEXADECIMAL_ABOVE_32_BITS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-hexadecimal-above-32-bits.yml",
        48311692154,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MAX_PARALLEL_INFINITY_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART_PROBE_PUSH,
    ".github/workflows/probe-max-parallel-infinity.yml",
    48311694364,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const INSERT_WITH_EMPTY_KEY_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    GO_SYNTAX_FINDINGS_WITHOUT_A_RUST_COUNTERPART_PROBE_PUSH,
    ".github/workflows/probe-insert-with-empty-key.yml",
    48311699329,
    GithubProbeOutcome::JobFailedBeforeItsSteps,
)
.with_github_message("Unexpected value ''");

const MAX_PARALLEL_RANGE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "c207cf12b52fe24ff96a4f51d2c0ba5fe3ff7201",
};

const EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "ebd49028a3cf050282143658d522c355b572fc3f",
};

const DOCKER_IMAGE_REFERENCE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "5b3e95cf8e2794a32a10706d42bd858991668fa6",
};

const CACHE_MODE_OPERATIONS_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "36ad02dd929489005fc13dfdb5ce5a5c30a423be",
};

const MAX_PARALLEL_RANGE_CONTROL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    MAX_PARALLEL_RANGE_PROBE_PUSH,
    ".github/workflows/probe-control.yml",
    48326249637,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const MAX_PARALLEL_ABOVE_31_BITS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        MAX_PARALLEL_RANGE_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-above-31-bits.yml",
        48326243455,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MAX_PARALLEL_LARGEST_32_BIT_VALUE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        MAX_PARALLEL_RANGE_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-largest-32-bit-value.yml",
        48326246574,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MAX_PARALLEL_NEGATIVE_ABOVE_32_BITS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        MAX_PARALLEL_RANGE_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-negative-above-32-bits.yml",
        48326234283,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MAX_PARALLEL_NEGATIVE_INFINITY_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        MAX_PARALLEL_RANGE_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-negative-infinity.yml",
        48326237300,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const MAX_PARALLEL_NOT_A_NUMBER_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        MAX_PARALLEL_RANGE_PROBE_PUSH,
        ".github/workflows/probe-max-parallel-not-a-number.yml",
        48326240551,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

const EMPTY_INSERTED_KEY_CONTROL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBE_PUSH,
    ".github/workflows/probe-control.yml",
    48326232650,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const EMPTY_INSERTED_KEY_IN_JOB_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBE_PUSH,
        ".github/workflows/probe-empty-inserted-key-in-job-env.yml",
        48326233042,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Unexpected value ''");

pub(crate) const EMPTY_INSERTED_KEY_IN_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        EMPTY_INSERTED_KEY_OUTSIDE_THE_WORKFLOW_ENV_PROBE_PUSH,
        ".github/workflows/probe-empty-inserted-key-in-step-env.yml",
        48326233111,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("Unexpected value ''");

const DOCKER_IMAGE_REFERENCE_CONTROL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    DOCKER_IMAGE_REFERENCE_PROBE_PUSH,
    ".github/workflows/probe-control.yml",
    48326236496,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const DOCKER_IMAGE_EMPTY_TAG_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        DOCKER_IMAGE_REFERENCE_PROBE_PUSH,
        ".github/workflows/probe-empty-tag.yml",
        48326236515,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Docker pull failed with exit code 1");

pub(crate) const DOCKER_IMAGE_PERCENT_IN_NAME_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        DOCKER_IMAGE_REFERENCE_PROBE_PUSH,
        ".github/workflows/probe-percent-in-image-name.yml",
        48326236505,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("Docker pull failed with exit code 1");

const CACHE_SAVE_WITHOUT_CACHE_MODE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    CACHE_MODE_OPERATIONS_PROBE_PUSH,
    ".github/workflows/probe-cache-save-without-cache-mode.yml",
    48326279506,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const CACHE_SAVE_UNDER_READ_CACHE_MODE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CACHE_MODE_OPERATIONS_PROBE_PUSH,
        ".github/workflows/probe-cache-save-under-read-cache-mode.yml",
        48326279161,
        GithubProbeOutcome::WorkflowRan,
    )
    .with_github_message(
        "Cache reservation failed: cache write denied: token has no writable scopes",
    );

pub(crate) const CACHE_RESTORE_UNDER_WRITE_ONLY_CACHE_MODE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CACHE_MODE_OPERATIONS_PROBE_PUSH,
        ".github/workflows/probe-cache-restore-under-write-only-cache-mode.yml",
        48326279487,
        GithubProbeOutcome::WorkflowRan,
    )
    .with_github_message("cache read denied: token has no readable scopes");

pub(crate) const CACHE_UNDER_NONE_CACHE_MODE_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CACHE_MODE_OPERATIONS_PROBE_PUSH,
        ".github/workflows/probe-cache-under-none-cache-mode.yml",
        48326279226,
        GithubProbeOutcome::WorkflowRan,
    );

pub(crate) const CALLER_READ_CACHE_MODE_CALLS_A_SAVING_WORKFLOW_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CACHE_MODE_OPERATIONS_PROBE_PUSH,
        ".github/workflows/probe-caller-read-cache-mode-calls-a-saving-workflow.yml",
        48326279522,
        GithubProbeOutcome::WorkflowRan,
    )
    .with_github_message("cache write denied: token has no writable scopes");

pub(crate) const CALLER_READ_CACHE_MODE_CALLS_A_WRITE_CACHE_MODE_JOB_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CACHE_MODE_OPERATIONS_PROBE_PUSH,
        ".github/workflows/probe-caller-read-cache-mode-calls-a-write-cache-mode-job.yml",
        48326279366,
        GithubProbeOutcome::RunFailedAtStartup,
    );

pub(crate) const CALLER_READ_CACHE_MODE_CALLS_A_JOB_CALLING_A_WRITE_CACHE_MODE_JOB_PROBE:
    GithubProbeMeasurement = GithubProbeMeasurement::new(
    CACHE_MODE_OPERATIONS_PROBE_PUSH,
    ".github/workflows/probe-caller-read-cache-mode-calls-a-job-calling-a-write-cache-mode-job.yml",
    48326279348,
    GithubProbeOutcome::RunFailedAtStartup,
);

const INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "b6b5ad2ec5a3bcf9afb2426f7f8531035c0daf18",
};

pub(crate) const MATRIX_INSERT_REPEATING_AN_AXIS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBE_PUSH,
        ".github/workflows/probe-matrix-insert-repeating-an-axis.yml",
        48331007202,
        GithubProbeOutcome::RunFailedAtStartup,
    );

const MATRIX_INSERT_A_NEW_AXIS_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBE_PUSH,
    ".github/workflows/probe-matrix-insert-a-new-axis.yml",
    48331007198,
    GithubProbeOutcome::WorkflowRan,
);

pub(crate) const STRATEGY_INSERT_REPEATING_FAIL_FAST_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBE_PUSH,
        ".github/workflows/probe-strategy-insert-repeating-fail-fast.yml",
        48331007052,
        GithubProbeOutcome::RunFailedAtStartup,
    );

const STRATEGY_INSERT_MAX_PARALLEL_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    INSERT_REPEATING_A_KEY_WHERE_THE_VALUE_IS_ANY_PROBE_PUSH,
    ".github/workflows/probe-strategy-insert-max-parallel.yml",
    48331006818,
    GithubProbeOutcome::WorkflowRan,
);

const LOCAL_ACTION_PATH_CASE_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "faab2cac367d8848c4d95cc92d84ba42b08d2fdf",
};

pub(crate) const LOCAL_ACTION_CASE_DIFFERS_ON_UBUNTU_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOCAL_ACTION_PATH_CASE_PROBE_PUSH,
        ".github/workflows/probe-local-action-case-differs-on-ubuntu.yml",
        48324342250,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("Can't find 'action.yml', 'action.yaml' or 'Dockerfile' under");

const LOCAL_ACTION_CASE_DIFFERS_ON_WINDOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOCAL_ACTION_PATH_CASE_PROBE_PUSH,
        ".github/workflows/probe-local-action-case-differs-on-windows.yml",
        48324341975,
        GithubProbeOutcome::WorkflowRan,
    );

const LOCAL_ACTION_CASE_MATCHES_ON_UBUNTU_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOCAL_ACTION_PATH_CASE_PROBE_PUSH,
        ".github/workflows/probe-local-action-case-matches-on-ubuntu.yml",
        48324342242,
        GithubProbeOutcome::WorkflowRan,
    );

const LOCAL_ACTION_CASE_MATCHES_ON_WINDOWS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        LOCAL_ACTION_PATH_CASE_PROBE_PUSH,
        ".github/workflows/probe-local-action-case-matches-on-windows.yml",
        48324342254,
        GithubProbeOutcome::WorkflowRan,
    );

const CONCURRENCY_FROM_AN_EXPRESSION_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "2eeb8588d813b2be2c6f5f9739b17518d2415844",
};

pub(crate) const CANCEL_IN_PROGRESS_TRUE_FROM_AN_EXPRESSION_WITH_QUEUE_MAX_PROBE:
    GithubProbeMeasurement = GithubProbeMeasurement::new(
    CONCURRENCY_FROM_AN_EXPRESSION_PROBE_PUSH,
    ".github/workflows/probe-cancel-in-progress-true-from-an-expression-with-queue-max.yml",
    48323965210,
    GithubProbeOutcome::RunFailedAtStartup,
);

pub(crate) const WHOLE_CONCURRENCY_EXPRESSION_WITH_QUEUE_MAX_AND_CANCEL_IN_PROGRESS_TRUE_PROBE:
    GithubProbeMeasurement = GithubProbeMeasurement::new(
    CONCURRENCY_FROM_AN_EXPRESSION_PROBE_PUSH,
    ".github/workflows/probe-whole-concurrency-expression-with-queue-max-and-cancel-in-progress-true.yml",
    48323965175,
    GithubProbeOutcome::RunFailedAtStartup,
);

const CONTROL_CANCEL_IN_PROGRESS_FALSE_FROM_AN_EXPRESSION_WITH_QUEUE_MAX_PROBE:
    GithubProbeMeasurement = GithubProbeMeasurement::new(
    CONCURRENCY_FROM_AN_EXPRESSION_PROBE_PUSH,
    ".github/workflows/probe-control-cancel-in-progress-false-from-an-expression-with-queue-max.yml",
    48323965177,
    GithubProbeOutcome::WorkflowRan,
);

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "54c1ea05b0e338bcaccd33bfa19aded292234413",
};

const WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBE_PUSH,
        ".github/workflows/probe-workflow-name-from-a-literal-expression.yml",
        48326958374,
        GithubProbeOutcome::WorkflowRan,
    );

const INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "15a9a9b36bf4a0525314e9b156f311df71a30b1e",
};

const ACTION_MANIFEST_NESTING_DEPTH_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "9dc5c2f2a3bb2939db2fa28826826928b214df3a",
};

pub(crate) const INSERT_MAPPING_IN_WORKFLOW_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-workflow-step-env.yml",
        48326963030,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_MAPPING_IN_JOB_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-job-env.yml",
        48326959648,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_MAPPING_IN_ACTION_STEP_WITH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-action-step-with.yml",
        48326967721,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("A mapping was not expected");

pub(crate) const INSERT_MAPPING_IN_ACTION_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ACTION_MANIFEST_NESTING_DEPTH_PROBE_PUSH,
        ".github/workflows/probe-action-manifest-nested-6-levels.yml",
        48323976074,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("A mapping was not expected");

pub(crate) const ACTION_MANIFEST_NESTED_101_LEVELS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ACTION_MANIFEST_NESTING_DEPTH_PROBE_PUSH,
        ".github/workflows/probe-action-manifest-nested-101-levels.yml",
        48323976711,
        GithubProbeOutcome::StepFailed,
    );

const ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBE_PUSH: GithubProbePush =
    GithubProbePush {
        repository: "kjanat/action-ref-lab",
        commit: "3b57a9211d7849d8342e616fe87310b00440c825",
    };

pub(crate) const UNKNOWN_KEY_NESTED_101_LEVELS_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        ACTION_MANIFEST_NESTING_DEPTH_UNDER_AN_UNKNOWN_KEY_PROBE_PUSH,
        ".github/workflows/probe-unknown-key-nested-101-levels.yml",
        48324323085,
        GithubProbeOutcome::StepFailed,
    );

const INSERT_EXPRESSION_IN_ACTION_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-expression-in-action-step-env.yml",
        48326967661,
        GithubProbeOutcome::WorkflowRan,
    );

const INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "96171f1a5f5d2fa14e7fecf3cff5f4df3b239948",
};

pub(crate) const INSERT_MAPPING_IN_JOB_CONTAINER_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-job-container-env.yml",
        48330744547,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_MAPPING_IN_SERVICE_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-service-env.yml",
        48330748685,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_MAPPING_IN_CONTAINER_ACTION_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-container-action-env.yml",
        48330753408,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("A mapping was not expected");

pub(crate) const INSERT_EXPRESSION_IN_JOB_CONTAINER_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_CONTAINER_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-expression-in-job-container-env.yml",
        48330753680,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message(
        "Exit code 1 returned from process: file name '/usr/bin/docker', arguments 'version --format '{{.Server.APIVersion}}''.",
    );

const CONTAINERS_ON_UBUNTU_SLIM_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "c8febbb5c3c2f6bfef08621c5fa87a595fbb17c9",
};

pub(crate) const JOB_CONTAINER_ON_UBUNTU_SLIM_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CONTAINERS_ON_UBUNTU_SLIM_PROBE_PUSH,
        ".github/workflows/probe-job-container-on-ubuntu-slim.yml",
        48386243872,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("failed to connect to the docker API at unix:///var/run/docker.sock");

pub(crate) const SERVICE_CONTAINER_ON_UBUNTU_SLIM_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        CONTAINERS_ON_UBUNTU_SLIM_PROBE_PUSH,
        ".github/workflows/probe-service-container-on-ubuntu-slim.yml",
        48386243919,
        GithubProbeOutcome::JobFailedBeforeItsSteps,
    )
    .with_github_message("failed to connect to the docker API at unix:///var/run/docker.sock");

const BRANCH_FILTER_BACKSLASH_BEFORE_LETTER_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "c6ff08f542134c09ac1c02adef7064dc79cebbd3",
};

pub(crate) const BRANCH_FILTER_BACKSLASH_BEFORE_LETTER_CONTROL_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        BRANCH_FILTER_BACKSLASH_BEFORE_LETTER_PROBE_PUSH,
        ".github/workflows/probe-branch-filter-backslash-before-letter-control.yml",
        48386278180,
        GithubProbeOutcome::WorkflowRan,
    );

const WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "e6065cc0fbe5970a8e3eaabfb47751f73484fe7e",
};

pub(crate) const EMPTY_WORKFLOW_FILE_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT_PROBE_PUSH,
    ".github/workflows/probe-empty-workflow-file.yml",
    48389530051,
    GithubProbeOutcome::WorkflowFileRejectedAtLoad,
);

pub(crate) const WORKFLOW_FILE_WITH_ONLY_A_COMMENT_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT_PROBE_PUSH,
        ".github/workflows/probe-workflow-file-with-only-a-comment.yml",
        48389526706,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT_CONTROL_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT_PROBE_PUSH,
        ".github/workflows/probe-workflow-file-without-a-yaml-document-control.yml",
        48389534019,
        GithubProbeOutcome::WorkflowRan,
    );

const INSERT_EXPRESSION_UNDER_CALL_WITH_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "495ff52fab5ccf9d3cdb69062f067fa6c9c5f6a7",
};

pub(crate) const INSERT_EXPRESSION_UNDER_CALL_WITH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_EXPRESSION_UNDER_CALL_WITH_PROBE_PUSH,
        ".github/workflows/probe-insert-expression-under-call-with.yml",
        48335243017,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

const INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBE_PUSH: GithubProbePush = GithubProbePush {
    repository: "kjanat/action-ref-lab",
    commit: "c095d0e67b02c9fb8c04b7364e041e3280f82c10",
};

pub(crate) const INSERT_SEQUENCE_IN_WORKFLOW_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-sequence-in-workflow-step-env.yml",
        48334683746,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_SEQUENCE_IN_ACTION_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-insert-sequence-in-action-step-env.yml",
        48334686377,
        GithubProbeOutcome::StepFailed,
    )
    .with_github_message("A sequence was not expected");

const CONTROL_INSERT_EXPRESSION_IN_WORKFLOW_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-control-insert-expression-in-workflow-step-env.yml",
        48334686527,
        GithubProbeOutcome::WorkflowRan,
    );

const CONTROL_INSERT_EXPRESSION_IN_ACTION_STEP_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_SEQUENCE_VALUE_IN_ENV_PROBE_PUSH,
        ".github/workflows/probe-control-insert-expression-in-action-step-env.yml",
        48334686414,
        GithubProbeOutcome::WorkflowRan,
    );

const INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBE_PUSH: GithubProbePush =
    GithubProbePush {
        repository: "kjanat/action-ref-lab",
        commit: "0b872ad34590c563cc45ea40aa1150c4a97409e9",
    };

pub(crate) const INSERT_A_NEW_KEY_UNDER_CALL_WITH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBE_PUSH,
        ".github/workflows/probe-control-insert-a-new-with-key.yml",
        48330164755,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_REPEATING_A_LITERAL_KEY_UNDER_CALL_WITH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_REPEATING_A_LITERAL_KEY_WHERE_A_MAPPING_IS_ALLOWED_PROBE_PUSH,
        ".github/workflows/probe-insert-repeating-a-literal-with-key.yml",
        48330161331,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

const INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBE_PUSH: GithubProbePush =
    GithubProbePush {
        repository: "kjanat/action-ref-lab",
        commit: "57635faa340be0d1f903895a4a53c89cd7aa8d61",
    };

pub(crate) const INSERT_MAPPING_IN_WORKFLOW_ENV_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-workflow-env.yml",
        48333671664,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

pub(crate) const INSERT_MAPPING_IN_WORKFLOW_STEP_WITH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBE_PUSH,
        ".github/workflows/probe-insert-mapping-in-workflow-step-with.yml",
        48333668132,
        GithubProbeOutcome::WorkflowFileRejectedAtLoad,
    );

const INSERT_EXPRESSION_IN_WORKFLOW_ENV_PROBE: GithubProbeMeasurement = GithubProbeMeasurement::new(
    INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBE_PUSH,
    ".github/workflows/probe-insert-expression-in-workflow-env.yml",
    48333675181,
    GithubProbeOutcome::WorkflowRan,
);

const INSERT_EXPRESSION_IN_WORKFLOW_STEP_WITH_PROBE: GithubProbeMeasurement =
    GithubProbeMeasurement::new(
        INSERT_WITH_A_MAPPING_VALUE_IN_WORKFLOW_ENV_AND_STEP_WITH_PROBE_PUSH,
        ".github/workflows/probe-insert-expression-in-workflow-step-with.yml",
        48333675223,
        GithubProbeOutcome::WorkflowRan,
    );

pub const GITHUB_PROBE_MEASUREMENTS: &[GithubProbeMeasurement] = &[
    WORKFLOW_NAME_FROM_A_LITERAL_EXPRESSION_PROBE,
    INSERT_MAPPING_IN_WORKFLOW_STEP_ENV_PROBE,
    INSERT_MAPPING_IN_JOB_ENV_PROBE,
    INSERT_MAPPING_IN_ACTION_STEP_WITH_PROBE,
    INSERT_MAPPING_IN_ACTION_STEP_ENV_PROBE,
    ACTION_MANIFEST_NESTED_101_LEVELS_PROBE,
    UNKNOWN_KEY_NESTED_101_LEVELS_PROBE,
    INSERT_EXPRESSION_IN_ACTION_STEP_ENV_PROBE,
    INSERT_MAPPING_IN_JOB_CONTAINER_ENV_PROBE,
    INSERT_MAPPING_IN_SERVICE_ENV_PROBE,
    INSERT_MAPPING_IN_CONTAINER_ACTION_ENV_PROBE,
    INSERT_EXPRESSION_IN_JOB_CONTAINER_ENV_PROBE,
    JOB_CONTAINER_ON_UBUNTU_SLIM_PROBE,
    SERVICE_CONTAINER_ON_UBUNTU_SLIM_PROBE,
    BRANCH_FILTER_BACKSLASH_BEFORE_LETTER_CONTROL_PROBE,
    EMPTY_WORKFLOW_FILE_PROBE,
    WORKFLOW_FILE_WITH_ONLY_A_COMMENT_PROBE,
    WORKFLOW_FILE_WITHOUT_A_YAML_DOCUMENT_CONTROL_PROBE,
    INSERT_MAPPING_IN_WORKFLOW_ENV_PROBE,
    INSERT_MAPPING_IN_WORKFLOW_STEP_WITH_PROBE,
    INSERT_EXPRESSION_IN_WORKFLOW_ENV_PROBE,
    INSERT_EXPRESSION_IN_WORKFLOW_STEP_WITH_PROBE,
    INSERT_A_NEW_KEY_UNDER_CALL_WITH_PROBE,
    INSERT_REPEATING_A_LITERAL_KEY_UNDER_CALL_WITH_PROBE,
    INSERT_EXPRESSION_UNDER_CALL_WITH_PROBE,
    INSERT_SEQUENCE_IN_WORKFLOW_STEP_ENV_PROBE,
    INSERT_SEQUENCE_IN_ACTION_STEP_ENV_PROBE,
    CONTROL_INSERT_EXPRESSION_IN_WORKFLOW_STEP_ENV_PROBE,
    CONTROL_INSERT_EXPRESSION_IN_ACTION_STEP_ENV_PROBE,
    TAB_AFTER_SEQUENCE_DASH_PROBE,
    TAB_BEFORE_COMMENT_LINE_PROBE,
    UNKNOWN_DIRECTIVE_PROBE,
    COLON_AT_FLOW_PLAIN_SCALAR_START_PROBE,
    ANCHOR_NAME_WITH_DOT_PROBE,
    ANCHOR_NAME_WITH_PLUS_PROBE,
    BYTE_ORDER_MARK_BEFORE_THE_FIRST_KEY_PROBE,
    ESCAPED_SLASH_IN_DOUBLE_QUOTES_PROBE,
    LEADING_DOCUMENT_END_MARKER_PROBE,
    UNKNOWN_KEY_AT_WORKFLOW_ROOT_PROBE,
    YAML_VERSION_1_2_DIRECTIVE_PROBE,
    BLOCK_SCALAR_INDENTATION_ZERO_PROBE,
    FLOW_IMPLICIT_KEY_SPANNING_LINES_PROBE,
    QUESTION_MARK_IN_FLOW_PLAIN_SCALAR_PROBE,
    DUPLICATE_STEP_ID_IGNORING_CASE_PROBE,
    JOB_ID_WITH_DOUBLE_UNDERSCORE_PREFIX_PROBE,
    JOB_CONTAINER_WITHOUT_IMAGE_PROBE,
    JOB_ID_OF_100_CHARACTERS_PROBE,
    SERVICE_WITHOUT_IMAGE_PROBE,
    ALIAS_TO_SCALAR_WHERE_MAPPING_IS_EXPECTED_PROBE,
    EVENT_NAME_TWICE_IGNORING_CASE_PROBE,
    RECURSIVE_ALIAS_PROBE,
    SCHEDULE_ENTRY_WITHOUT_CRON_PROBE,
    SCHEDULE_WITH_NULL_VALUE_PROBE,
    STEP_KEY_IN_UPPER_CASE_PROBE,
    UNDEFINED_ALIAS_PROBE,
    UNKNOWN_EVENT_NAME_PROBE,
    MATRIX_WITH_EMPTY_INCLUDE_ONLY_PROBE,
    JOB_CONTAINER_WITH_EMPTY_IMAGE_PROBE,
    JOB_PERMISSIONS_NULL_PROBE,
    REUSABLE_WORKFLOW_OUTSIDE_WORKFLOWS_DIRECTORY_PROBE,
    UNKNOWN_EVENT_NAME_IN_SEQUENCE_PROBE,
    UNKNOWN_EVENT_NAME_AS_STRING_PROBE,
    MATRIX_VECTOR_WITHOUT_VALUES_PROBE,
    JOB_PERMISSIONS_WRITE_STRING_PROBE,
    WAIT_ALL_FALSE_PROBE,
    SCHEDULE_WITH_UNKNOWN_TIMEZONE_PROBE,
    EXPRESSION_IN_BACKGROUND_PROBE,
    CONCURRENCY_QUEUE_MAX_WITH_CANCEL_IN_PROGRESS_PROBE,
    EMPTY_SCHEDULE_SEQUENCE_PROBE,
    EMPTY_WORKFLOWS_FILTER_PROBE,
    SNAPSHOT_VERSION_WITH_UNCLOSED_CHARACTER_CLASS_PROBE,
    NUMBER_INPUT_DEFAULT_IS_A_STRING_LITERAL_PROBE,
    BOOLEAN_INPUT_DEFAULT_IS_A_STRING_LITERAL_PROBE,
    DOLLAR_OUTSIDE_PROBE,
    DOT_OUTSIDE_PROBE,
    DOT_NESTED_DIRECTORY_PROBE,
    DOLLAR_NESTED_DIRECTORY_PROBE,
    CALL_CYCLE_PROBE,
    NULL_VALUE_FOR_NUMBER_INPUT_PROBE,
    BOOLEAN_INPUT_GIVEN_YES_PROBE,
    BOOLEAN_INPUT_GIVEN_A_QUOTED_WORD_PROBE,
    PERMISSIONS_THROUGH_INTERMEDIATE_PROBE,
    NUMBER_INPUT_GIVEN_A_WORD_PROBE,
    NULL_VALUE_FOR_BOOLEAN_INPUT_PROBE,
    CALL_OF_A_PUSH_ONLY_WORKFLOW_PROBE,
    CALL_OF_A_MISSING_WORKFLOW_FILE_PROBE,
    BOOLEAN_INPUT_GIVEN_QUOTED_TRUE_PROBE,
    NUMBER_INPUT_GIVEN_EXPRESSION_TRUE_PROBE,
    NUMBER_INPUT_GIVEN_EXPRESSION_STRING_FIVE_PROBE,
    BOOLEAN_INPUT_GIVEN_EXPRESSION_STRING_TRUE_PROBE,
    NUMBER_INPUT_GIVEN_QUOTED_FIVE_PROBE,
    BOOLEAN_INPUT_GIVEN_EXPRESSION_ONE_PROBE,
    NUMBER_INPUT_GIVEN_A_FORMATTED_WORD_PROBE,
    CHAIN_OF_FIFTY_WORKFLOWS_PROBE,
    CHAIN_OF_TWENTY_WORKFLOWS_PROBE,
    CHAIN_OF_TWELVE_WORKFLOWS_PROBE,
    NUMBER_INPUT_GIVEN_GITHUB_RUN_NUMBER_PROBE,
    NUMBER_INPUT_DEFAULT_IS_A_QUOTED_FIVE_PROBE,
    BOOLEAN_INPUT_DEFAULT_IS_A_QUOTED_TRUE_PROBE,
    FILTER_PATTERN_UNTERMINATED_CHARACTER_CLASS_PROBE,
    WAIT_INSIDE_PARALLEL_GROUP_PROBE,
    WAIT_ON_UNKNOWN_STEP_PROBE,
    FILTER_PATTERN_EMPTY_CHARACTER_CLASS_PROBE,
    STEP_WITH_RUN_AND_USES_PROBE,
    WAIT_ON_ITSELF_PROBE,
    STEP_WITHOUT_RUN_OR_USES_PROBE,
    CRON_STEP_SIZE_ZERO_PROBE,
    FILTER_PATTERN_PLUS_AFTER_WILDCARD_PROBE,
    FILTER_PATTERN_UNDERSCORE_IN_CHARACTER_CLASS_PROBE,
    NESTED_PARALLEL_GROUP_PROBE,
    UNAVAILABLE_FUNCTION_PROBE,
    CRON_WITH_SIX_FIELDS_PROBE,
    CANCEL_INSIDE_PARALLEL_GROUP_PROBE,
    CRON_MINUTE_OUT_OF_RANGE_PROBE,
    CRON_UNKNOWN_MONTH_NAME_PROBE,
    RUNNER_GROUP_WITH_UNKNOWN_PREFIX_PROBE,
    RUNNER_GROUP_WITHOUT_NAME_PROBE,
    WAIT_ON_RESERVED_STEP_ID_PROBE,
    UNKNOWN_PERMISSION_SCOPE_PROBE,
    UNAVAILABLE_CONTEXT_PROBE,
    FILTER_PATTERN_RANGE_WITHOUT_END_PROBE,
    PERMISSION_LEVEL_ADMIN_PROBE,
    REUSABLE_WORKFLOW_NOT_A_YAML_FILE_PROBE,
    CRON_RANGE_STARTS_AFTER_END_PROBE,
    CRON_WITH_FOUR_FIELDS_PROBE,
    FILTER_PATTERN_QUESTION_MARK_AFTER_WILDCARD_PROBE,
    JOB_WITH_EMPTY_STEPS_PROBE,
    UNKNOWN_VARIABLE_PROBE,
    FILTER_PATTERN_RANGE_OF_LETTER_AND_DIGIT_PROBE,
    FILTER_PATTERN_REVERSED_RANGE_PROBE,
    JOB_WITHOUT_STEPS_KEY_PROBE,
    MODELS_PERMISSION_WRITE_PROBE,
    DOCKER_STEP_ON_MACOS_PROBE,
    EMPTY_ACTION_MANIFEST_PROBE,
    WRONG_INPUT_TYPE_CALL_IN_SKIPPED_JOB_PROBE,
    SECRET_NOT_DECLARED_BY_WORKFLOW_PROBE,
    EXECUTION_FILE_MISSING_PROBE,
    WRONG_INPUT_TYPE_CALL_PROBE,
    DOCKER_ACTION_CALL_ON_UBUNTU_SLIM_PROBE,
    JOB_CONTAINER_ON_MACOS_PROBE,
    FORMAT_PLACEHOLDER_WITHOUT_CLOSING_BRACE_PROBE,
    SCRIPT_WITHOUT_EXECUTABLE_BIT_PROBE,
    JOB_CONTAINER_ON_WINDOWS_PROBE,
    SERVICE_CONTAINER_ON_WINDOWS_PROBE,
    REQUIRED_SECRET_NOT_SUPPLIED_PROBE,
    REQUIRED_INPUT_NOT_SUPPLIED_PROBE,
    DOCKER_STEP_ON_WINDOWS_PROBE,
    INPUT_NOT_DECLARED_BY_WORKFLOW_PROBE,
    DOCKER_ACTION_CALL_ON_WINDOWS_PROBE,
    INVALID_JSON_ARGUMENT_PROBE,
    CHOICE_INPUT_WITH_EMPTY_OPTIONS_PROBE,
    NUMBER_INPUT_GIVEN_FIVE_POINT_FIVE_PROBE,
    INPUT_DEFAULT_READS_A_LATER_INPUT_PROBE,
    INPUT_DEFAULT_READS_ITSELF_PROBE,
    CHAIN_OF_ELEVEN_WORKFLOWS_PROBE,
    NULL_LITERAL_FOR_STRING_INPUT_PROBE,
    TILDE_FOR_STRING_INPUT_PROBE,
    NULL_VALUE_FOR_STRING_INPUT_PROBE,
    STRING_INPUT_GIVEN_EXPRESSION_FIVE_PROBE,
    STRING_INPUT_GIVEN_EXPRESSION_TRUE_PROBE,
    NUMBER_INPUT_GIVEN_FROM_JSON_OF_GITHUB_RUN_NUMBER_PROBE,
    BACKGROUND_INSIDE_PARALLEL_GROUP_PROBE,
    BOOLEAN_INPUT_DEFAULT_FROM_A_STRING_INPUT_PROBE,
    DOLLAR_INSIDE_PROBE,
    CONTAINER_CREDENTIALS_WITH_USERNAME_ONLY_PROBE,
    EMPTY_RUNS_ON_SEQUENCE_PROBE,
    INVALID_CONTAINER_IMAGE_PROBE,
    BARE_EXCLAMATION_TAG_PROBE,
    JOB_CONTAINER_EMPTY_STRING_PROBE,
    WAIT_WITH_EXPRESSION_PROBE,
    EXPRESSION_IN_CANCEL_PROBE,
    EVENT_NAME_IN_UPPER_CASE_IN_SEQUENCE_PROBE,
    ANNOTATION_COLUMNS_ON_SEVERAL_LINES_PROBE,
    ANNOTATION_WORDING_PROBE,
    ANNOTATION_COUNT_LIMITS_PROBE,
    WORKFLOW_ENVIRONMENT_IN_A_CALLED_WORKFLOW_PROBE,
    USES_WITH_SPACES_PROBE,
    BASH_SET_OPTION_VALUE_WITH_DASH_PROBE,
    BASH_SET_OPTION_VALUE_WITH_DASH_IN_DEFAULTS_PROBE,
    BASH_UNKNOWN_LONG_OPTION_PROBE,
    BASH_UNKNOWN_SHORT_OPTION_PROBE,
    BASH_UNKNOWN_SHOPT_OPTION_PROBE,
    BASH_LONG_OPTION_AFTER_SHORT_OPTION_PROBE,
    BASH_VALID_OPTIONS_PROBE,
    EXPRESSION_AS_DEFAULTS_PROBE,
    EXPRESSION_AS_EVENT_CONFIGURATION_PROBE,
    EXPRESSION_AS_JOB_OUTPUTS_PROBE,
    EXPRESSION_AS_JOB_PROBE,
    EXPRESSION_AS_SCHEDULE_ENTRY_PROBE,
    EXPRESSION_AS_STEP_PROBE,
    EXPRESSION_AS_WORKFLOW_DISPATCH_INPUT_PROBE,
    STRING_AS_EVENT_CONFIGURATION_PROBE,
    COLON_IN_REPOSITORY_PATH_PROBE,
    DOT_SEGMENT_IN_REPOSITORY_PATH_PROBE,
    WHITESPACE_IN_GIT_REF_PROBE,
    STEP_USES_BUILTIN_NAME_WITH_REF_PROBE,
    STEP_USES_BUILTIN_NAME_PROBE,
    STEP_USES_PATH_LEAVING_THE_REPOSITORY_PROBE,
    JOB_USES_CONTAINER_IMAGE_PROBE,
    JOB_USES_BUILTIN_NAME_PROBE,
    JOB_USES_WHITESPACE_IN_REPOSITORY_PATH_PROBE,
    SYMBOLIC_LINK_IN_THE_WORKFLOWS_DIRECTORY_PROBE,
    DOCKER_ACTION_CALL_IN_SKIPPED_JOB_PROBE,
    DOCKER_ACTION_CALL_IN_SKIPPED_STEP_PROBE,
    BASH_SET_OPTION_AFTER_THE_SCRIPT_PATH_PROBE,
    BASH_SCRIPT_PATH_AS_SET_OPTION_VALUE_PROBE,
    CANCEL_IN_PROGRESS_TRUE_FROM_AN_EXPRESSION_WITH_QUEUE_MAX_PROBE,
    WHOLE_CONCURRENCY_EXPRESSION_WITH_QUEUE_MAX_AND_CANCEL_IN_PROGRESS_TRUE_PROBE,
    CONTROL_CANCEL_IN_PROGRESS_FALSE_FROM_AN_EXPRESSION_WITH_QUEUE_MAX_PROBE,
    LOCAL_ACTION_CASE_DIFFERS_ON_UBUNTU_PROBE,
    LOCAL_ACTION_CASE_DIFFERS_ON_WINDOWS_PROBE,
    LOCAL_ACTION_CASE_MATCHES_ON_UBUNTU_PROBE,
    LOCAL_ACTION_CASE_MATCHES_ON_WINDOWS_PROBE,
    MATRIX_INSERT_REPEATING_AN_AXIS_PROBE,
    MATRIX_INSERT_A_NEW_AXIS_PROBE,
    STRATEGY_INSERT_REPEATING_FAIL_FAST_PROBE,
    STRATEGY_INSERT_MAX_PARALLEL_PROBE,
    MAX_PARALLEL_RANGE_CONTROL_PROBE,
    MAX_PARALLEL_ABOVE_31_BITS_PROBE,
    MAX_PARALLEL_LARGEST_32_BIT_VALUE_PROBE,
    MAX_PARALLEL_NEGATIVE_ABOVE_32_BITS_PROBE,
    MAX_PARALLEL_NEGATIVE_INFINITY_PROBE,
    MAX_PARALLEL_NOT_A_NUMBER_PROBE,
    EMPTY_INSERTED_KEY_CONTROL_PROBE,
    EMPTY_INSERTED_KEY_IN_JOB_ENV_PROBE,
    EMPTY_INSERTED_KEY_IN_STEP_ENV_PROBE,
    DOCKER_IMAGE_REFERENCE_CONTROL_PROBE,
    DOCKER_IMAGE_EMPTY_TAG_PROBE,
    DOCKER_IMAGE_PERCENT_IN_NAME_PROBE,
    CACHE_SAVE_WITHOUT_CACHE_MODE_PROBE,
    CACHE_SAVE_UNDER_READ_CACHE_MODE_PROBE,
    CACHE_RESTORE_UNDER_WRITE_ONLY_CACHE_MODE_PROBE,
    CACHE_UNDER_NONE_CACHE_MODE_PROBE,
    CALLER_READ_CACHE_MODE_CALLS_A_SAVING_WORKFLOW_PROBE,
    CALLER_READ_CACHE_MODE_CALLS_A_WRITE_CACHE_MODE_JOB_PROBE,
    CALLER_READ_CACHE_MODE_CALLS_A_JOB_CALLING_A_WRITE_CACHE_MODE_JOB_PROBE,
    MAX_PARALLEL_ABOVE_32_BITS_PROBE,
    MAX_PARALLEL_HEXADECIMAL_ABOVE_32_BITS_PROBE,
    MAX_PARALLEL_INFINITY_PROBE,
    INSERT_WITH_EMPTY_KEY_PROBE,
];
