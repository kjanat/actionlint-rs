#!/usr/bin/env -S deno run --no-config --no-lock --node-modules-dir=none -A
// deno-lint-ignore-file no-import-prefix
import { choice, noul, TypeSafeClient } from 'https://esm.sh/@typesafe-ai/sdk@0.7';
import { pooledMap } from 'jsr:@std/async@1/pool';

const defectChecks = {
	ambiguousName: noul('Does the same domain term mean two different things in this file?', {
		true: 'Two uses of the same term refer to different concepts and require different interpretations.',
		false: 'The term has one meaning across its uses. Reusing local variable names in separate functions is normal.',
	}),
	obscureName: noul(
		'Does the reader have to inspect a function body to discover what domain operation its public name stands for?',
		{
			true:
				'A public name describes an implementation maneuver or uses unexplained private jargon in place of the operation.',
			false:
				'The name and signature identify the operation using ordinary vocabulary or established terms of the domain.',
		},
	),
	overloadedValue: noul('Does a single value stand for two outcomes that this file needs to tell apart?', {
		true: 'Different outcomes collapse into one value and later code checks other state to infer which occurred.',
		false: 'Distinct outcomes stay distinguishable, or both deliberately have the same behavior.',
	}),
	invalidState: noul('Do fields allow a combination that this file explicitly treats as impossible?', {
		true: 'A branch rejects a contradictory combination that callers can directly construct.',
		false: 'Construction enforces the invariant, or validation handles raw external input at the boundary.',
	}),
	policy: noul('Does a shared data type store a decision specific to one consumer?', {
		true: 'A field on a domain object dictates a particular UI, reporting or editing action.',
		false: 'The type stores observed facts, or it is itself a result for that specific consumer.',
	}),
	reconstruction: noul('Does code search the original input to recover the origin of a value it already extracted?', {
		true: 'It already has a value but has to rediscover which part of the input produced it.',
		false: 'The origin travels with the value, or the search is an ordinary lookup by a supplied key.',
	}),
	guesswork: noul('Does the code infer a structured relationship from incidental text formatting?', {
		true: 'Nearby characters or spelling similarity stand in for a relationship between parsed objects.',
		false: 'The code follows explicit identifiers, recorded positions or actual grammar rules.',
	}),
	ambiguity: noul('Does the implementation let incidental iteration order resolve competing matches?', {
		true: 'A different traversal order could silently select a different valid answer.',
		false: 'The operation defines precedence, returns all matches or reports ambiguity.',
	}),
	silentFailure: noul('Does a failure become indistinguishable from a successful empty result?', {
		true: 'An error path discards the error and returns the ordinary result for zero matches.',
		false: 'The operation reports failure or uncertainty. An ordinary lookup miss is a valid result.',
	}),
	duplicateRule: noul('Would changing one domain rule require editing two independent implementations in this file?', {
		true: 'Separate production paths each implement the same decision for the same kind of input.',
		false: 'The paths share a decision, handle distinct cases or compare against a test oracle.',
	}),
	redundantLayer: noul('Does a type exist solely to forward operations to another type?', {
		true: 'The wrapper exposes the same contract with no added invariant, translation or isolation.',
		false: 'The wrapper restricts valid operations, converts representations or hides a dependency.',
	}),
	specialCase: noul('Does a production branch recognize a specific example by its literal contents?', {
		true: 'A particular input bypasses the general behavior without an explained domain rule.',
		false: 'The literal is a specified keyword, protocol constant, documented exception or test input.',
	}),
	repeatedWork: noul('Can a single request rerun a whole-input computation separately for each item?', {
		true: 'A per-item loop or fallback invokes a full parse, scan or rebuild on each iteration.',
		false: 'Each iteration works on its own item or queries a precomputed index. Separate tests are separate inputs.',
	}),
	copying: noul('Does the code make a new full-size copy of the input for each candidate?', {
		true: 'Each candidate can trigger construction of another full input buffer.',
		false: 'The code uses shared storage, slices, or a single output buffer for the entire operation.',
	}),
	circularTest: noul(
		'Does an assertion in this file use the operation under test to calculate its own expected answer?',
		{
			true: 'The expected and actual sides invoke the same decision procedure.',
			false: 'There is no such assertion, or the test uses an independent calculation or explicit expected values.',
		},
	),
	vacuousTest: noul('Does an assertion in this file silently pass when a required result is missing?', {
		true: 'An assertion intended to verify a positive result succeeds on an empty or absent result.',
		false:
			'There is no positive assertion, or it requires the result to exist. Testing for absence deliberately is valid.',
	}),
	wrongFixture: noul('Does a test in this file set up conditions that prevent its named scenario from occurring?', {
		true: 'A visible fixture condition rules out the behavior that the test claims to exercise.',
		false: 'There is no such test or the fixture permits the stated scenario.',
	}),
} as const;

const mechanismChecks = {
	parserInLoop: noul('Does a loop body call a whole-file parser or script reader on the same text buffer?', {
		true: 'Each iteration parses or re-reads the full script or file text.',
		false: 'Parsing happens once outside the loop, or each iteration handles only its own slice.',
	}),
	rewriteThenParse: noul('Does code change the source string with replace or insert immediately before parsing?', {
		true: 'A string mutation prepares text that is then fed to a parser in the same flow.',
		false: 'Parsing uses the original buffer, or mutation is unrelated to parsing.',
	}),
	substringProbing: noul('Does code discover locations by scanning for identifier substrings in raw text?', {
		true: 'Candidate spans come from find or window walks over the source string.',
		false: 'Locations come from parser spans, indices recorded during an earlier pass, or explicit coordinates.',
	}),
	precomputedIndex: noul('Does code build a sorted or hashed index once and query it for later lookups?', {
		true: 'There is a one-time build step and later queries use that structure.',
		false: 'Each lookup rescans from scratch without a shared index.',
	}),
	independentTestOracle: noul(
		'Does a test compare output to expectations from brute force, literals, or a second implementation?',
		{
			true: 'Expected values are not produced by calling the same function under test.',
			false: 'There is no such test, or expected values are computed only via the implementation under test.',
		},
	),
} as const;

const labels: Record<keyof typeof defectChecks | keyof typeof mechanismChecks, string> = {
	ambiguousName: 'Same term, two meanings',
	obscureName: 'Name hides the operation',
	overloadedValue: 'One value, two outcomes',
	invalidState: 'Constructible invalid state',
	policy: 'Consumer policy in shared type',
	reconstruction: 'Re-find provenance in source',
	guesswork: 'Structure from text shape',
	ambiguity: 'Order picks the answer',
	silentFailure: 'Failure looks like empty success',
	duplicateRule: 'Same rule twice in file',
	redundantLayer: 'Pass-through wrapper type',
	specialCase: 'Literal bypasses general rule',
	repeatedWork: 'Whole input work per item',
	copying: 'Full copy per candidate',
	circularTest: 'Test oracle calls subject',
	vacuousTest: 'Positive assert on absence',
	wrongFixture: 'Fixture blocks scenario',
	parserInLoop: 'Parse entire buffer in loop',
	rewriteThenParse: 'Mutate string then parse',
	substringProbing: 'Substring scan for spans',
	precomputedIndex: 'One-shot index for lookup',
	independentTestOracle: 'Test uses independent expected',
};

const primaryIssue = choice('What is the single strongest reason to change this file?', {
	none: 'Nothing here clearly dominates. At most minor or localized weaknesses.',
	provenance: 'The file recovers positions or identities by searching or rewriting source text.',
	repeated_scan: 'The file may re-run full-input parsing or scanning per candidate or per loop item.',
	duplicate_logic: 'The same domain rule appears in more than one production path in this file.',
	state_model: 'Callers can build states the file treats as impossible, or one value masks distinct outcomes.',
	test_gap: 'Tests are missing, circular, vacuous, or fixtures cannot exercise the named behavior.',
});

const defectIds = Object.keys(defectChecks) as (keyof typeof defectChecks)[];
const mechanismIds = Object.keys(mechanismChecks) as (keyof typeof mechanismChecks)[];
const questions = { ...defectChecks, ...mechanismChecks, primaryIssue };
const client = new TypeSafeClient({ defaultModel: 'jev-latest', logLevel: 'warn' });

type Verdict = 'yes' | 'lean_yes' | 'unclear' | 'lean_no' | 'no';

function verdict(p: number): Verdict {
	if (p >= 0.7) return 'yes';
	if (p >= 0.55) return 'lean_yes';
	if (p > 0.45) return 'unclear';
	if (p >= 0.3) return 'lean_no';
	return 'no';
}

function finding(id: keyof typeof labels, p: number) {
	return { id, label: labels[id], p, verdict: verdict(p) };
}

function summary(
	primary: { choice: string; confidence: number },
	findings: ReturnType<typeof finding>[],
	mechanisms: ReturnType<typeof finding>[],
) {
	const parts: string[] = [];
	if (primary.choice !== 'none' && primary.confidence >= 0.45) {
		parts.push(`Primary: ${primary.choice} (${primary.confidence.toFixed(2)})`);
	}
	for (const item of findings.filter((f) => f.verdict === 'yes' || f.verdict === 'lean_yes').slice(0, 4)) {
		parts.push(`${item.label} (${item.p.toFixed(2)})`);
	}
	for (const item of mechanisms.filter((m) => m.verdict === 'yes').slice(0, 3)) {
		parts.push(`Mechanism: ${item.label} (${item.p.toFixed(2)})`);
	}
	return parts.length ? parts.join('; ') : 'No strong defects flagged.';
}

async function review(path: string) {
	const source = await Deno.readTextFile(path);
	const { answers } = await client.systemOne(
		{ state: { path, source }, questions },
		{ headers: source.length > 30000 ? { 'TypeSafe-Danger-Zone-Long-Context': 'true' } : {} },
	);
	const defects = defectIds.map((id) => finding(id, answers[id].noul));
	const mechanisms = mechanismIds.map((id) => finding(id, answers[id].noul));
	const primary = {
		choice: answers.primaryIssue.choice,
		confidence: answers.primaryIssue.confidence,
		probabilities: answers.primaryIssue.probabilities,
	};
	defects.sort((a, b) => b.p - a.p);
	mechanisms.sort((a, b) => b.p - a.p);
	const flagged = defects.filter((f) => f.verdict === 'yes' || f.verdict === 'lean_yes' || f.verdict === 'unclear');
	const mechanized = mechanisms.filter((m) => m.verdict === 'yes' || m.verdict === 'lean_yes');
	return {
		file: path,
		summary: summary(primary, defects, mechanisms),
		primary,
		peak: defects[0],
		findings: flagged,
		mechanisms: mechanized,
	};
}

const listed = await new Deno.Command('git', {
	args: ['ls-files', '-z', '--deduplicate', '--', ...Deno.args],
	stderr: 'inherit',
}).output();
if (!listed.success) Deno.exit(listed.code ?? 1);
const paths = new TextDecoder().decode(listed.stdout).split('\0').filter(Boolean);
if (!paths.length) throw new Error('No tracked files matched.');

const runAt = new Date().toISOString();
const rows = [];
for await (const row of pooledMap(6, paths, async (path) => {
	try {
		const result = await review(path);
		return { at: runAt, ...result };
	} catch (error) {
		console.error(path, error);
		Deno.exitCode = 1;
		return undefined;
	}
})) {
	if (row) rows.push(row);
}

rows.sort((a, b) => {
	const byPeak = b.peak.p - a.peak.p;
	return byPeak !== 0 ? byPeak : a.file.localeCompare(b.file);
});

const logPath = new URL('review.ndjson', import.meta.url);
const log = await Deno.open(logPath, { create: true, append: true, write: true });
console.error(logPath.pathname);
const out = new TextEncoder();
const runHeader = { kind: 'run', at: runAt, files: rows.length, argv: Deno.args };
const headerBytes = out.encode(JSON.stringify(runHeader) + '\n');
await log.write(headerBytes);
for (const row of rows) {
	const line = JSON.stringify(row) + '\n';
	const bytes = out.encode(line);
	await Deno.stdout.write(bytes);
	await log.write(bytes);
}
log.close();
