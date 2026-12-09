import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { initSync, lintFiles } from '../pkg/actionlint_rs.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const binary = fileURLToPath(
	new URL(`../target/debug/actionlint${process.platform === 'win32' ? '.exe' : ''}`, import.meta.url),
);
const project = new URL('./fixtures/browser-project/', import.meta.url);
const projectDirectory = 'tests/fixtures/browser-project';
initSync({ module: readFileSync(new URL('../pkg/actionlint_rs_bg.wasm', import.meta.url)) });

function projectFiles(directory = project, prefix = '') {
	return readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
		const path = `${prefix}${entry.name}`;
		return entry.isDirectory()
			? projectFiles(new URL(`${entry.name}/`, directory), `${path}/`)
			: [{ path, text: readFileSync(new URL(entry.name, directory), 'utf8') }];
	});
}

const browserNotes = [
	{ kind: 'rule-limited-here', rule: 'executable-bit', reason: 'needs-git-file-modes' },
];

const location = (file, start, end, startPosition, endPosition) => ({
	file,
	byteSpan: { start, end },
	start: { line: startPosition[0], column: startPosition[1] },
	end: { line: endPosition[0], column: endPosition[1] },
});

test('lintFiles checks a workflow together with its local action and states its column unit', () => {
	const result = lintFiles(projectFiles());
	const workflow = '.github/workflows/ci.yml';
	assert.equal(result.columnUnit, 'utf-16-code-units');
	assert.equal(result.complete, false);
	assert.deepEqual(result.incompleteness, [
		{
			kind: 'analysis-incomplete',
			reason: '"https://github.com/actions/checkout@v4" names a host other than github.com, so its contract is unknown',
		},
		...browserNotes,
	]);
	assert.deepEqual(result.ruleDefects, []);
	assert.deepEqual(result.diagnostics.map(diagnostic => [diagnostic.rule, diagnostic.code, diagnostic.severity]), [
		['vendor-lock-in', 'repository-url-in-uses', 'error'],
		['unknown-input', 'input-not-declared-by-action', 'warning'],
		['swapped-startswith-endswith-arguments', 'literal-searched-for-computed-affix', 'warning'],
		['expression-reference', 'unknown-variable', 'error'],
		['script-injection', 'untrusted-interpolation', 'error'],
	]);
	assert.deepEqual(result.diagnostics[0], {
		rule: 'vendor-lock-in',
		code: 'repository-url-in-uses',
		severity: 'error',
		message: 'uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref',
		help: 'write "actions/checkout@v4"',
		location: location(workflow, 91, 129, [7, 15], [7, 53]),
		reportedThrough: [],
		fixes: [{
			title: 'Write "actions/checkout@v4"',
			applicability: 'safe',
			edits: [{ location: location(workflow, 91, 129, [7, 15], [7, 53]), replacement: 'actions/checkout@v4' }],
		}],
	});
	assert.equal(result.diagnostics[2].fixes[0].applicability, 'needs-review');
	assert.deepEqual(result.diagnostics[4].location.start, { line: 12, column: 53 });
});

test('the configuration argument configures the check, and a declared plugin is a note', () => {
	const result = lintFiles(projectFiles(), {
		path: '.github/actionlint.yaml',
		text:
			'lint:\n  rules:\n    disable: [vendor-lock-in]\n    mystery: 1\nplugins:\n  - name: example\n    component: plugins/example.wasm\n',
	});
	assert.ok(result.diagnostics.every(diagnostic => diagnostic.rule !== 'vendor-lock-in'));
	const configuration = result.diagnostics.filter(diagnostic => diagnostic.rule === 'configuration');
	assert.equal(configuration.length, 1);
	assert.equal(configuration[0].location.file, '.github/actionlint.yaml');
	assert.equal(configuration[0].location.start.line, 4);
	assert.equal(configuration[0].message, 'setting "lint.rules.mystery" is not a configuration setting');
	assert.equal(configuration[0].help, null);
	assert.deepEqual(result.incompleteness.slice(-2), [
		...browserNotes,
		{ kind: 'plugin-not-available-here', plugin: './plugins/example.wasm' },
	]);
});

test('lintFiles rejects invalid and repeated paths and stays usable afterwards', () => {
	const file = text => ({ path: '.github/workflows/ci.yml', text });
	for (
		const [path, message, help] of [
			['', 'file path "" is invalid: the path is empty', null],
			[
				'/abs.yml',
				'file path "/abs.yml" is invalid: the path starts with "/"',
				'give a path relative to the repository root',
			],
			['a//b.yml', 'file path "a//b.yml" is invalid: the path holds an empty segment', null],
			['./a.yml', 'file path "./a.yml" is invalid: the path holds a "." or ".." segment', null],
			['a\\b.yml', 'file path "a\\\\b.yml" is invalid: the path holds "\\"', 'separate segments with "/"'],
		]
	) {
		assert.throws(() => lintFiles([{ path, text: 'on: push\n' }]), { message, help });
	}
	assert.throws(() => lintFiles([file('on: push\n'), file('on: push\n')]), {
		message: 'file path ".github/workflows/ci.yml" is given twice',
		help: null,
	});
	assert.throws(() => lintFiles([{ path: 'a.yml' }]));
	assert.throws(() => lintFiles([file('on: push\n')], file('lint: {}\n')), {
		message: 'file path ".github/workflows/ci.yml" is given twice',
	});
	assert.throws(() => lintFiles([file('on: push\n')], { path: 'actionlint.ini', text: '' }), {
		message: 'actionlint.ini: the configuration file name ends in none of .yaml, .yml, .json, .jsonc and .toml',
	});
	const after = lintFiles([
		file('on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n'),
	]);
	assert.deepEqual(after.diagnostics, []);
	assert.deepEqual(after.incompleteness, browserNotes);
	assert.deepEqual(lintFiles([]).diagnostics, []);
});

test('the browser package and actionlint check report the same findings for the same files', () => {
	const native = spawnSync(
		binary,
		[
			'check',
			'--format',
			'json',
			'--no-config',
			'--offline',
			'--cache-directory',
			'target/browser-comparison-cache',
			projectDirectory,
		],
		{ cwd: root, encoding: 'utf8', shell: false, timeout: 30_000 },
	);
	assert.ifError(native.error);
	assert.equal(native.status, 1, native.stderr);
	const expected = JSON.parse(native.stdout).diagnostics.map(diagnostic => ({
		rule: diagnostic.rule,
		code: diagnostic.code,
		severity: diagnostic.severity,
		message: diagnostic.message,
		help: diagnostic.help ?? null,
		file: diagnostic.location.file.slice(projectDirectory.length + 1),
		byteSpan: diagnostic.location.byte_span,
	}));
	const actual = lintFiles(projectFiles()).diagnostics.map(diagnostic => ({
		rule: diagnostic.rule,
		code: diagnostic.code,
		severity: diagnostic.severity,
		message: diagnostic.message,
		help: diagnostic.help,
		file: diagnostic.location.file,
		byteSpan: diagnostic.location.byteSpan,
	}));
	assert.deepEqual(actual, expected);
});

const SETUP_NODE_COMMIT = '49933ea5288caeca8642d1e84afbd3f7d6820020';
const workflowThatCallsSetupNode = {
	path: '.github/workflows/ci.yml',
	text: readFileSync(new URL('./fixtures/browser-remote-action/ci.yml', import.meta.url), 'utf8'),
};

test('lintFiles names the remote data it lacks and checks against the data its caller retrieved', () => {
	const commitOfSetupNode = { kind: 'commit-of-revision', owner: 'actions', repository: 'setup-node', gitRef: 'v4' };
	const manifestOfSetupNode = {
		kind: 'text-of-file',
		owner: 'actions',
		repository: 'setup-node',
		commit: SETUP_NODE_COMMIT,
		path: 'action.yml',
	};
	const withoutAnswers = lintFiles([workflowThatCallsSetupNode]);
	assert.deepEqual(withoutAnswers.unansweredRemoteRequests, [commitOfSetupNode]);
	assert.deepEqual(withoutAnswers.incompleteness[0], {
		kind: 'analysis-incomplete',
		reason:
			'"actions/setup-node@v4" could not be retrieved, so its contract is unknown: the request failed: the caller of lintFiles has not retrieved it',
	});

	const commit = { ...commitOfSetupNode, retrieved: { kind: 'commit', commit: SETUP_NODE_COMMIT } };
	assert.deepEqual(lintFiles([workflowThatCallsSetupNode], null, [commit]).unansweredRemoteRequests, [
		manifestOfSetupNode,
	]);

	const manifest = {
		...manifestOfSetupNode,
		retrieved: {
			kind: 'text',
			text: readFileSync(new URL('./fixtures/browser-remote-action/setup-node-action.yml', import.meta.url), 'utf8'),
		},
	};
	const complete = lintFiles([workflowThatCallsSetupNode], null, [commit, manifest]);
	assert.deepEqual(complete.unansweredRemoteRequests, []);
	assert.deepEqual(complete.incompleteness, browserNotes);
	assert.deepEqual(complete.diagnostics.map(diagnostic => [diagnostic.message, diagnostic.help]), [
		['input "node_version" is not declared by action "actions/setup-node@v4"', 'it accepts "node-version"'],
	]);

	const failed = {
		...commitOfSetupNode,
		retrieved: { kind: 'retrieval-failed', detail: 'GitHub answered with status 403' },
	};
	const afterAFailure = lintFiles([workflowThatCallsSetupNode], null, [failed]);
	assert.deepEqual(afterAFailure.unansweredRemoteRequests, []);
	assert.equal(
		afterAFailure.incompleteness[0].reason,
		'"actions/setup-node@v4" could not be retrieved, so its contract is unknown: the request failed: GitHub answered with status 403',
	);
	assert.throws(() => lintFiles([workflowThatCallsSetupNode], null, [{ kind: 'surprise' }]));
});

test('the browser package checks a shell script with ShellCheck', () => {
	const result = lintFiles([{
		path: '.github/workflows/ci.yml',
		text: readFileSync(new URL('./fixtures/browser-shell-script/ci.yml', import.meta.url), 'utf8'),
	}]);
	assert.deepEqual(result.diagnostics.map(diagnostic => [diagnostic.rule, diagnostic.location.start.line]), [
		['shellcheck', 8],
	]);
	assert.ok(result.diagnostics[0].message.startsWith('SC2086'), result.diagnostics[0].message);
});

test('the TypeScript declaration types lintFiles and its result', () => {
	const declaration = readFileSync(new URL('../pkg/actionlint_rs.d.ts', import.meta.url), 'utf8');
	for (
		const expected of [
			'export function lintFiles(\n\tfiles: ProjectFile[],\n\tconfiguration?: ProjectFile | null,\n\tretrievedRemoteData?: RetrievedRemoteData[] | null,\n): LintResult;',
			'export interface ProjectFile {\n\tpath: string;\n\ttext: string;\n}',
			'export interface LintResult {\n\tcolumnUnit: ColumnUnitName;\n\tcomplete: boolean;\n\tincompleteness: IncompletenessNote[];\n\tdiagnostics: LintDiagnostic[];\n\truleDefects: RuleDefectReport[];\n\tunansweredRemoteRequests: RemoteRequest[];\n}',
			"export type ColumnUnitName = 'utf-16-code-units';",
			'export interface LintDiagnostic {\n\trule: string;\n\tcode: string;\n\tseverity: DiagnosticSeverity;\n\tmessage: string;\n\thelp: string | null;\n\tlocation: SourceLocation;\n\treportedThrough: SourceLocation[];\n\tfixes: LintFix[];\n}',
			'export interface SourceLocation {\n\tfile: string | null;\n\tbyteSpan: ByteSpan;\n\tstart: SourcePosition | null;\n\tend: SourcePosition | null;\n}',
			"export type IncompletenessNote =\n\t| { kind: 'analysis-incomplete'; reason: string }\n\t| { kind: 'rule-not-available-here'; rule: string; reason: RuleUnavailabilityReason }\n\t| { kind: 'rule-limited-here'; rule: string; reason: RuleUnavailabilityReason }\n\t| { kind: 'plugin-not-available-here'; plugin: string };",
		]
	) {
		assert.ok(declaration.includes(expected), expected);
	}
	assert.ok(!declaration.includes('lintText'));
});
