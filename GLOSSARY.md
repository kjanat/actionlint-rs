# Glossary

**Calling line**: the `uses:` line of a project file that calls an action or a
reusable workflow of another repository.
*Avoid*: call site of a dependency, user line

**Evaluation point**: the place in a run where GitHub reads the text under a
finding that it rejects: when it loads the workflow file, when the runner loads
the action at the step that uses it, when the runner sets up the job, when it
evaluates the `env` or `if` of a step, or when it runs the step.
*Avoid*: run effect, effect on the run, failure stage

**GitHub rejection**: GitHub refusing the text under a finding, either when it
loads the file that holds the text or when it evaluates the place that holds
it. Text without a GitHub rejection is text that GitHub accepts.
*Avoid*: run effect, effect on the run, fails the run

**Shell command options**: the options that the `shell:` value passes to the
interpreter, together with the options the runner adds by default for bash and
sh, such as `-e`.
*Avoid*: startup options, shell startup, options at start

**Unevaluated**: a place in a document that a rule did not evaluate, together
with the reason it did not.
*Avoid*: skip note, skipped rule note, skipped analysis, rules skipped,
rule-skipped
