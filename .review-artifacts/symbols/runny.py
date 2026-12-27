from pathlib import Path
import json, subprocess, concurrent.futures, os

root = Path(__file__).parent
exe = "/home/kjanat/projects/runny-mc-fuzzface/src/Runny/bin/Debug/net8.0/runny"
cases = []


def add(name, command, text, context=None):
    args = [exe, command, "--engine", "next"]
    if context is not None:
        args += ["--context", json.dumps(context)]
    if command == "parse-workflow":
        args += ["--anchors"]
    cases.append((name, args, text))


for file in ("cases.txt", "environment.txt"):
    for case in (root / file).read_text().strip().split("\n===\n"):
        name, body = case.split("\n", 1)
        for n, t in enumerate(body.split("\n---\n")):
            add(
                name + (" callee" if n else ""),
                "parse-action" if t.startswith("name: action") else "parse-workflow",
                t,
            )
for name, t in {
    "step env": """- id: compile
  name: ${{ env.BUILD }}
  env:
    BUILD: inner
    COPY: ${{ env.BUILD }}
  run: echo ok""",
    "background": "- id: serve\n  run: sleep 1\n  background: true",
    "wait": "- wait: serve",
    "cancel": "- cancel: serve",
    "wait-all": "- wait-all: true",
    "parallel": "- parallel:\n    - run: echo yes\n    - run: echo ok",
    "duplicate": "- id: read\n  run: echo a\n- id: read\n  run: echo b",
}.items():
    add(name, "eval-step", t, {"env": {"BUILD": "outer"}})
context = {
    "env": {"BUILD": "provided"},
    "job": {"services": {"db": {"id": "db1"}}},
    "vars": {"VERSION": "1.0"},
    "needs": {"build": {"outputs": {"version": "v1"}}},
    "steps": {"read": {"outputs": {"version": "v2"}}},
    "inputs": {"flag": True},
    "github": {"event": {"inputs": {"flag": "true"}}},
}
for expr in [
    "env.build",
    "env.BUILD",
    "env.unknown",
    "env['BUILD']",
    "job.services.db.id",
    "vars.VERSION",
    "needs[format('{0}', 'build')].outputs.version",
    "toJSON(needs.*.outputs.version)",
    "toJSON(steps.*.outputs.version)",
    "steps.READ.outputs.version",
    "inputs.flag",
    "github.event.inputs.flag",
]:
    add(expr, "eval-expr", expr, context)
for name, args, t in list(cases):
    if name in [
        "wait and cancel",
        "parallel group",
        "wait list",
        "wait exact",
        "wait case",
    ]:
        for schema in ("workflow-root-new", "workflow-root-strict"):
            cases.append((name + " " + schema, args + ["--workflow-schema", schema], t))


def run(case):
    name, args, t = case
    e = {k: v for k, v in os.environ.items() if not k.startswith("RUNNY_")}
    p = subprocess.run(args + [t], capture_output=True, text=True, env=e, timeout=18)
    return dict(
        case=name,
        args=args,
        input=t,
        status=p.returncode,
        result=json.loads(p.stdout) if p.stdout.strip().startswith("{") else p.stdout,
        stderr=p.stderr,
    )


with concurrent.futures.ThreadPoolExecutor(4) as pool:
    results = list(pool.map(run, cases))
(root / "runny.json").write_text(json.dumps(results, indent=2))
for item in results:
    r = item["result"]
    if not isinstance(r, dict) or not r.get("engines"):
        print(item["case"], item["status"], item["stderr"][:130])
        continue
    eng = r["engines"][0]
    print(
        item["case"],
        item["status"],
        eng.get("accepted"),
        eng.get("kind", ""),
        str(eng.get("canonical", eng.get("templateErrors", eng.get("exception", ""))))[
            :120
        ],
    )
print(len(results), "cases")
