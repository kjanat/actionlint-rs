//! Shared declaration traversal for expression and mapping lookups.
use crate::*;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(crate) struct Index<'a> {
    pub by_owner: BTreeMap<DeclarationOwner, Vec<&'a Expression>>,
    pub expressions: BTreeMap<ExpressionId, (&'a Expression, Vec<DeclarationOwner>)>,
    pub references: BTreeMap<ReferenceId, (&'a Located<Read>, &'a Expression)>,
    pub bindings_by_owner: BTreeMap<DeclarationOwner, Vec<&'a Located<Entry>>>,
    pub bindings: BTreeMap<BindingId, (&'a Located<Entry>, DeclarationOwner, Option<ContextName>)>,
    pub inputs: BTreeMap<InputId, (InputDeclaration<'a>, DeclarationOwner)>,
    pub secrets: BTreeMap<SecretId, (&'a Secret, WorkflowId)>,
}

impl<'a> Index<'a> {
    fn expr(&mut self, owner: DeclarationOwner, expr: &'a Expression) {
        for child in expr.walk() {
            let (_, owners) = self
                .expressions
                .entry(child.key())
                .or_insert_with(|| (child, vec![]));
            if !owners.contains(&owner) {
                self.by_owner.entry(owner).or_default().push(child);
                owners.push(owner)
            }
            if let Expr::Read(read) = child.node() {
                self.references.insert(read.key(), (read, child));
            }
        }
    }

    fn setting<T>(&mut self, owner: DeclarationOwner, setting: &'a Setting<T>) -> Option<&'a T> {
        match setting {
            Setting::Expression(expr) => {
                self.expr(owner, expr);
                None
            }
            Setting::Literal(value) => Some(value),
        }
    }

    fn parts(&mut self, owner: DeclarationOwner, parts: &'a [Part]) {
        for part in parts {
            if let Part::Expression(expr) = part {
                self.expr(owner, expr)
            }
        }
    }
    fn text(&mut self, owner: DeclarationOwner, text: &'a Text) {
        match text {
            Text::Expression(expr) => self.expr(owner, expr),
            Text::Template(parts) => self.parts(owner, parts),
            Text::Literal(_) => {}
        }
    }
    fn value(&mut self, owner: DeclarationOwner, value: &'a Value) {
        match value {
            Value::Expression(expr) => self.expr(owner, expr),
            Value::Template(parts) => self.parts(owner, parts),
            Value::Array(values) => {
                for v in values {
                    self.value(owner, v)
                }
            }
            Value::Object(map) => {
                for v in map.values() {
                    self.value(owner, v)
                }
            }
            Value::Null
            | Value::Runtime
            | Value::Boolean(_)
            | Value::Number(_)
            | Value::String(_) => {}
        }
    }

    pub fn entry(
        &mut self,
        owner: DeclarationOwner,
        entry: &'a Located<Entry>,
        kind: impl Into<Option<ContextName>>,
    ) {
        let kind = kind.into();
        if self
            .bindings
            .insert(entry.key(), (entry, owner, kind))
            .is_none()
        {
            self.bindings_by_owner.entry(owner).or_default().push(entry);
        }
        match &entry.value {
            Entry::Insert(expr) => self.expr(owner, expr),
            Entry::InsertMapping(map) => self.mapping(owner, map, kind),
            Entry::Computed { key, value } => {
                self.expr(owner, key);
                self.value(owner, value)
            }
            Entry::Set { value, .. } => self.value(owner, value),
        }
    }

    fn mapping(
        &mut self,
        owner: DeclarationOwner,
        map: &'a Mapping,
        kind: impl Into<Option<ContextName>>,
    ) {
        let kind = kind.into();
        for entry in map {
            self.entry(owner, entry, kind)
        }
    }
    fn env(&mut self, owner: DeclarationOwner, env: &'a Option<Setting<Mapping>>) {
        if let Some(value) = env
            && let Some(map) = self.setting(owner, value)
        {
            self.mapping(owner, map, ContextName::Env)
        }
    }
    fn defaults(&mut self, owner: DeclarationOwner, defaults: &'a Defaults) {
        for text in [&defaults.shell, &defaults.working_directory]
            .into_iter()
            .flatten()
        {
            self.text(owner, &text.value)
        }
    }
    fn concurrency(&mut self, owner: DeclarationOwner, concurrency: &'a Concurrency) {
        match concurrency {
            Concurrency::Group(group) => self.text(owner, &group.value),
            Concurrency::Expression(expr) => self.expr(owner, expr),
            Concurrency::Configured {
                group,
                queue,
                cancel_in_progress,
            } => {
                self.text(owner, &group.value);
                if let Some(q) = queue {
                    self.setting(owner, &q.value);
                }
                if let Some(c) = cancel_in_progress {
                    self.setting(owner, &c.value);
                }
            }
        }
    }

    fn default_input(&mut self, owner: DeclarationOwner, kind: &'a InputType) {
        match kind {
            InputType::Boolean(Some(v)) => {
                self.setting(owner, &v.value);
            }
            InputType::Number(Some(v)) => {
                self.setting(owner, &v.value);
            }
            InputType::String(Some(v)) => self.text(owner, &v.value),
            InputType::Boolean(None) | InputType::Number(None) | InputType::String(None) => {}
        }
    }

    pub fn workflow(&mut self, w: &'a Workflow) {
        let owner = DeclarationOwner::Workflow(w.key());
        if let Some(name) = &w.run_name {
            self.text(owner, &name.value)
        }
        if let Some(c) = &w.concurrency {
            self.concurrency(owner, &c.value)
        }
        if let Some(c) = &w.cache_mode {
            self.setting(owner, &c.value);
        }
        if let Some(defaults) = &w.defaults
            && let Some(d) = self.setting(owner, &defaults.value)
        {
            self.defaults(owner, d)
        }
        self.env(owner, &w.env);
        for trigger in &w.triggers {
            if let Trigger::Call(contract) = &trigger.value {
                for input in &contract.inputs {
                    self.inputs
                        .insert(input.key(), (InputDeclaration::Workflow(input), owner));
                    self.default_input(owner, &input.kind);
                }
                for secret in &contract.secrets {
                    self.secrets.insert(secret.key(), (secret, w.key()));
                }
                for output in &contract.outputs {
                    self.entry(owner, &output.binding, ContextName::Jobs)
                }
            }
            if let Trigger::Dispatch(inputs) = &trigger.value {
                for input in inputs {
                    self.inputs
                        .insert(input.key(), (InputDeclaration::Dispatch(input), owner));
                    if let DispatchType::Scalar(kind) = &input.kind {
                        self.default_input(owner, kind)
                    }
                }
            }
        }
    }

    fn strategy(&mut self, owner: DeclarationOwner, setting: &'a Setting<Strategy>) {
        let Some(strategy) = self.setting(owner, setting) else {
            return;
        };
        for field in &strategy.fields {
            match &field.value {
                StrategyField::Insert(nested) => self.strategy(owner, nested),
                StrategyField::FailFast(flag) => {
                    self.setting(owner, flag);
                }
                StrategyField::MaxParallel(count) => {
                    self.setting(owner, count);
                }
                StrategyField::Matrix(Matrix::Expression(e)) => self.expr(owner, e),
                StrategyField::Matrix(Matrix::Axes {
                    axes,
                    include,
                    exclude,
                }) => {
                    self.mapping(owner, axes, ContextName::Matrix);
                    for rows in [include, exclude].into_iter().flatten() {
                        if let Some(rows) = self.setting(owner, &rows.value) {
                            for row in rows {
                                if let Some(map) = self.setting(owner, row) {
                                    self.mapping(owner, map, ContextName::Matrix)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn container(&mut self, owner: DeclarationOwner, c: &'a Container) {
        if let Some(image) = c.image.value() {
            self.text(owner, &image.value);
        }
        if let Some(o) = &c.options {
            self.text(owner, &o.value)
        }
        for values in [&c.ports, &c.volumes].into_iter().flatten() {
            if let Some(items) = self.setting(owner, values) {
                for text in items {
                    self.text(owner, &text.value)
                }
            }
        }
        if let Some(credentials) = &c.credentials
            && let Some(credentials) = self.setting(owner, credentials)
        {
            self.text(owner, &credentials.username.value);
            if let CredentialRef::Expression(expr) = &credentials.password {
                self.expr(owner, expr)
            }
        }
        // Container variables enter a process without declaring expression env keys.
        if let Some(value) = &c.env
            && let Some(map) = self.setting(owner, value)
        {
            self.mapping(owner, map, None)
        }
    }
    fn services(&mut self, owner: DeclarationOwner, setting: &'a Setting<Services>) {
        let Some(services) = self.setting(owner, setting) else {
            return;
        };
        for service in services {
            match &service.value {
                ServiceEntry::Insert(s) => self.services(owner, s),
                ServiceEntry::Named { name, definition } => {
                    self.text(owner, &name.value);
                    if let Some(service) = self.setting(owner, definition) {
                        self.container(owner, &service.container);
                        for text in [&service.entrypoint, &service.command]
                            .into_iter()
                            .flatten()
                        {
                            self.text(owner, &text.value)
                        }
                    }
                }
            }
        }
    }

    pub fn job(&mut self, j: &'a Job) {
        let owner = DeclarationOwner::Job(j.key());
        if let Some(name) = &j.name {
            self.text(owner, &name.value)
        }
        if let Some(c) = &j.concurrency {
            self.concurrency(owner, &c.value)
        }
        if let Some(c) = &j.cache_mode {
            self.setting(owner, &c.value);
        }
        if let Some(c) = &j.condition {
            self.expr(owner, c)
        }
        if let Some(s) = &j.strategy {
            self.strategy(owner, s)
        }
        match &j.kind {
            JobKind::Call { workflow, secrets } => {
                if let WorkflowRef::Dynamic(expr) = &workflow.uses.value {
                    self.expr(owner, expr)
                }
                self.mapping(owner, &workflow.inputs, ContextName::Inputs);
                if let Secrets::Pass(map) = secrets {
                    self.mapping(owner, map, ContextName::Secrets)
                }
            }
            JobKind::Steps(body) => {
                self.mapping(owner, &body.outputs, ContextName::Jobs);
                self.env(owner, &body.env);
                if let Some(s) = &body.defaults
                    && let Some(d) = self.setting(owner, &s.value)
                {
                    self.defaults(owner, d)
                }
                for s in [&body.timeout_minutes, &body.cancel_timeout_minutes]
                    .into_iter()
                    .flatten()
                {
                    self.setting(owner, &s.value);
                }
                if let Some(c) = &body.continue_on_error {
                    self.setting(owner, &c.value);
                }
                if let Some(c) = &body.container
                    && let Some(container) = self.setting(owner, c)
                {
                    self.container(owner, container)
                }
                if let Some(s) = &body.services {
                    self.services(owner, s)
                }
                if let Some(d) = &body.deployment
                    && let Some(dep) = self.setting(owner, d)
                {
                    self.text(owner, &dep.name.value);
                    if let Some(url) = &dep.url {
                        self.text(owner, &url.value)
                    }
                    if let Some(flag) = &dep.deployment {
                        self.setting(owner, &flag.value);
                    }
                }
                if let Some(s) = &body.snapshot
                    && let Snapshot::Configured {
                        image_name,
                        condition,
                        version,
                    } = &s.value
                {
                    self.text(owner, &image_name.value);
                    if let Some(c) = condition {
                        self.expr(owner, c)
                    }
                    if let Some(v) = version {
                        self.text(owner, &v.value)
                    }
                }
                match &body.runs_on.value {
                    RunsOn::Missing => {}
                    RunsOn::Expression(expr) => self.expr(owner, expr),
                    RunsOn::Labels(labels) => {
                        for label in labels {
                            self.text(owner, label)
                        }
                    }
                    RunsOn::LabelMapping(labels) => self.runner_labels(owner, &labels.value),
                    RunsOn::Group { name, labels } => {
                        self.text(owner, &name.value);
                        if let Some(labels) = labels {
                            self.runner_labels(owner, labels);
                        }
                    }
                }
            }
        }
    }

    fn runner_labels(&mut self, owner: DeclarationOwner, labels: &'a Setting<Vec<Located<Text>>>) {
        if let Some(labels) = self.setting(owner, labels) {
            for label in labels {
                self.text(owner, &label.value);
            }
        }
    }

    pub fn action(&mut self, a: &'a Action) {
        let owner = DeclarationOwner::Action(a.key());
        for input in &a.inputs {
            self.inputs
                .insert(input.key(), (InputDeclaration::Action(input), owner));
            if let Some(value) = &input.kind.default {
                self.text(owner, &value.value)
            }
        }
        match &a.runs {
            ActionKind::Composite { outputs, .. } => {
                for output in outputs {
                    self.entry(owner, &output.binding, ContextName::Steps)
                }
            }
            ActionKind::JavaScript { pre, post, .. } | ActionKind::Docker { pre, post, .. } => {
                for hook in [pre, post].into_iter().flatten() {
                    if let Some(c) = &hook.condition {
                        self.expr(owner, c)
                    }
                }
                if let ActionKind::Docker { env, args, .. } = &a.runs {
                    self.mapping(owner, env, None);
                    for arg in args {
                        self.text(owner, &arg.value)
                    }
                }
            }
            ActionKind::Plugin { .. } | ActionKind::Invalid(_) => {}
        }
    }

    fn action_inputs(&mut self, owner: DeclarationOwner, inputs: &'a Setting<Mapping>) {
        if let Some(map) = self.setting(owner, inputs) {
            self.mapping(owner, map, ContextName::Inputs);
        }
    }

    pub fn step(&mut self, s: &'a Step) {
        let owner = DeclarationOwner::Step(s.key());
        if let Some(n) = &s.name {
            self.text(owner, &n.value)
        }
        if let Some(c) = &s.continue_on_error {
            self.setting(owner, &c.value);
        }
        if let Some(options) = s.options() {
            if let Some(t) = &options.timeout_minutes {
                self.setting(owner, &t.value);
            }
            if let Some(c) = &options.condition {
                self.expr(owner, c)
            }
            self.env(owner, &options.env);
        }
        match &s.kind {
            StepKind::Run {
                settings, script, ..
            } => {
                self.defaults(owner, settings);
                self.text(owner, &script.value)
            }
            StepKind::Uses { action, .. } => {
                self.action_inputs(owner, &action.inputs);
                if let ActionRef::Dynamic(expr) = &action.uses.value {
                    self.expr(owner, expr)
                }
            }
            StepKind::Docker {
                args,
                entrypoint,
                inputs,
                ..
            } => {
                for arg in [args, entrypoint].into_iter().flatten() {
                    self.text(owner, &arg.value)
                }
                self.action_inputs(owner, inputs);
            }
            StepKind::Wait(w) => {
                for target in w.entries() {
                    self.text(owner, &target.value);
                }
            }
            StepKind::Cancel(target) => self.text(owner, &target.value),
            StepKind::Parallel(_) | StepKind::Invalid(_) | StepKind::WaitAll(_) => {}
        }
    }
}
