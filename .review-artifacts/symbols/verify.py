"""Run after run.sh. A failing check prints the missing or incorrectly linked token."""

import json
from pathlib import Path
import re

base = Path(__file__).parent
cases = [
    part.splitlines()[0] for part in (base / "cases.txt").read_text().split("\n===\n")
]
out = dict(
    part.split("\n", 1)
    for part in (base / "output.txt").read_text().strip().split("\n\n")
)
if list(out) != cases:
    raise SystemExit("Recapture output for the current cases.txt.")
checks = []


def check(label, actual, expected):
    checks.append(actual == expected)
    print(
        "PASS" if checks[-1] else f"FAIL expected {expected!r}, got {actual!r}", label
    )


def refs(case, line=None, resolved=True):
    return [
        (kind, name, pos, target)
        for kind, name, pos, target in re.findall(
            r"^  (\w+) (\S+) (\d+:\d+) .*? -> (\S+)", out[case], re.M
        )
        if (line is None or line == pos)
        and (not resolved or target.startswith("Symbol("))
    ]


dep = "dependency visibility"
check("direct dependency", [r[1] for r in refs(dep, "0:13")], ["build", "version"])
for line, label in [("0:18", "indirect dependency"), ("0:22", "unrelated job")]:
    check(label, refs(dep, line), [])
check("steps in job if", refs("step timing", "0:5"), [])
check("jobs in run", refs("jobs unavailable", "0:6"), [])
check("dispatch-only key passed by caller", refs("dual inputs", "0:7"), [])
check(
    "only inputs.target and github.event.inputs.other bind",
    sorted(r[1] for r in refs("dual inputs", "1:14")),
    ["other", "target"],
)
check(
    "one reference per token in if",
    sorted(r[2] for r in refs("implicit versus explicit")),
    ["0:12", "0:8", "0:9"],
)
inner = lambda case: sorted(r[1] for r in refs(case) if r[2].startswith("1:"))
check("local action internals", inner("local output control"), ["read", "tag", "ver"])
check(
    "remote action internals",
    inner("remote output control"),
    inner("local output control"),
)
missing = {"stage", "token", "source", "VERSION", "FILE"}
check(
    "unresolved call keys and outputs",
    sorted(missing - {r[1] for r in refs("no target", resolved=False)}),
    [],
)
for case, kind in [
    ("computed owner alone", "JobOutput"),
    ("step output wildcard", "StepOutput"),
]:
    tracked = any(r[:2] == (kind, "version") for r in refs(case, resolved=False))
    unknown = (
        f"{kind} version " in out[case]
        and "runtime=true" in out[case].split(f"{kind} version ")[1].splitlines()[0]
    )
    check(
        case + " records version or marks its scope incomplete",
        tracked or unknown,
        True,
    )
for case in ("script location", "same span two keys"):
    names = re.findall(
        r"^SymbolId\(\d+\) StepOutput (\w+) (\[.*\]) runtime=", out[case], re.M
    )
    check(
        case,
        [json.loads(json.loads(spans)[0].split(" ", 1)[1]) for _, spans in names],
        [name for name, _ in names],
    )
alias = refs("aliased step in two jobs")
check("alias resolves separately in each job", len({r[3] for r in alias}), 2)
check(
    "workflow inputs, secret and output chain",
    sorted(r[1] for r in refs("workflow calls with outputs and secret")),
    sorted("target token make out read ver call call version target token".split()),
)
print(f"{sum(checks)} passed, {checks.count(False)} failed")
raise SystemExit(int(not all(checks)))
