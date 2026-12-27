import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { DocumentSnapshot, initSync, LanguageServer, lintFiles } from '../pkg/actionlint_rs.js';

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

const WORKFLOW_PATH = '.github/workflows/ci.yml';

const textUnderTheByteSpan = (text, place) =>
	Buffer.from(text).subarray(place.byteSpan.start, place.byteSpan.end).toString();

const findingsWithTheirTexts = (result, textOfEachFile) =>
	result.diagnostics.map(diagnostic => [
		diagnostic.location.file,
		diagnostic.rule,
		diagnostic.code,
		textUnderTheByteSpan(textOfEachFile[diagnostic.location.file], diagnostic.location),
	]);

const noteKindsWithTheirTexts = (result, text) =>
	result.incompleteness.map(note => [
		note.kind,
		...(note.locations ?? []).map(place => textUnderTheByteSpan(text, place)),
	]);

const rulesAndCodes = result => result.diagnostics.map(diagnostic => [diagnostic.rule, diagnostic.code]);

test('lintFiles checks a set of virtual files without a file system and reports an unknown input at its name', () => {
	const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: ./actions/setup
        with:
          versoin: 1
`;
	const actionManifest = `name: Setup
description: Set up the tools
inputs:
  version:
    description: Version of the tools
runs:
  using: composite
  steps:
    - run: echo setup
      shell: bash
`;
	const result = lintFiles([
		{ path: WORKFLOW_PATH, text: workflow },
		{ path: 'actions/setup/action.yml', text: actionManifest },
	]);
	assert.deepStrictEqual(
		findingsWithTheirTexts(result, { [WORKFLOW_PATH]: workflow, 'actions/setup/action.yml': actionManifest }),
		[[WORKFLOW_PATH, 'unknown-input', 'input-not-declared-by-action', 'versoin']],
	);
	assert.deepStrictEqual(result.ruleDefects, []);
});

test('lintFiles states its column unit, counts columns in UTF-16 code units and gives a diagnostic these keys', () => {
	const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: https://github.com/actions/checkout@v4
      - run: echo "café 🦀 \${{ missing.value }}"
`;
	const result = lintFiles([{ path: WORKFLOW_PATH, text: workflow }]);
	assert.strictEqual(result.columnUnit, 'utf-16-code-units');
	assert.deepStrictEqual(Object.keys(result), [
		'columnUnit',
		'complete',
		'incompleteness',
		'diagnostics',
		'ruleDefects',
		'unansweredRemoteRequests',
	]);

	const [unknownContext] = result.diagnostics.filter(diagnostic => diagnostic.rule === 'expression-reference');
	const { start, end } = unknownContext.location;
	const lineOfTheFinding = workflow.split('\n')[start.line - 1];
	assert.deepStrictEqual(
		[lineOfTheFinding.slice(start.column - 1, end.column - 1), textUnderTheByteSpan(workflow, unknownContext.location)],
		['missing', 'missing'],
	);

	const [repositoryUrl] = result.diagnostics.filter(diagnostic => diagnostic.rule === 'vendor-lock-in');
	assert.deepStrictEqual(
		{
			diagnostic: Object.keys(repositoryUrl),
			location: Object.keys(repositoryUrl.location),
			byteSpan: Object.keys(repositoryUrl.location.byteSpan),
			position: Object.keys(repositoryUrl.location.start),
			fix: Object.keys(repositoryUrl.fixes[0]),
			edit: Object.keys(repositoryUrl.fixes[0].edits[0]),
		},
		{
			diagnostic: [
				'rule',
				'code',
				'severity',
				'message',
				'cause',
				'help',
				'location',
				'foundInside',
				'reportedThrough',
				'fixes',
			],
			location: ['file', 'byteSpan', 'start', 'end'],
			byteSpan: ['start', 'end'],
			position: ['line', 'column'],
			fix: ['title', 'applicability', 'edits'],
			edit: ['location', 'replacement'],
		},
	);
});

function withTheEditsApplied(text, edits) {
	return edits
		.toSorted((first, second) => second.location.byteSpan.start - first.location.byteSpan.start)
		.reduce(
			(rewritten, edit) =>
				Buffer.concat([
					rewritten.subarray(0, edit.location.byteSpan.start),
					Buffer.from(edit.replacement),
					rewritten.subarray(edit.location.byteSpan.end),
				]),
			Buffer.from(text),
		)
		.toString();
}

test('the edits of a safe fix applied to the text remove the finding', () => {
	const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - name: Café 🦀
        uses: https://github.com/actions/checkout@v4
`;
	const repositoryUrlFindings = text =>
		lintFiles([{ path: WORKFLOW_PATH, text }]).diagnostics.filter(diagnostic => diagnostic.rule === 'vendor-lock-in');
	const before = repositoryUrlFindings(workflow);
	assert.deepStrictEqual(
		before.map(diagnostic => [diagnostic.code, diagnostic.fixes.map(fix => fix.applicability)]),
		[['repository-url-in-uses', ['safe']]],
	);
	const fixed = withTheEditsApplied(workflow, before[0].fixes[0].edits);
	assert.strictEqual(fixed, workflow.replace('https://github.com/actions/checkout@v4', 'actions/checkout@v4'));
	assert.deepStrictEqual(repositoryUrlFindings(fixed), []);
});

test('the configuration argument configures the check, and a declared plugin is a note', () => {
	const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: https://github.com/actions/checkout@v4
`;
	const configuration = `lint:
  rules:
    disable: [vendor-lock-in]
    mystery: 1
plugins:
  - name: example
    component: plugins/example.wasm
`;
	const files = [{ path: WORKFLOW_PATH, text: workflow }];
	assert.deepStrictEqual(rulesAndCodes(lintFiles(files)), [['vendor-lock-in', 'repository-url-in-uses']]);
	const configured = lintFiles(files, { path: '.github/actionlint.yaml', text: configuration });
	assert.deepStrictEqual(
		findingsWithTheirTexts(configured, { '.github/actionlint.yaml': configuration }),
		[['.github/actionlint.yaml', 'configuration', 'unknown-configuration-key', 'mystery']],
	);
	assert.deepStrictEqual(configured.incompleteness.slice(-1), [
		{ kind: 'plugin-not-available-here', plugin: './plugins/example.wasm' },
	]);
});

test('lintFiles throws an error with a message and a help text for an invalid path and stays usable afterwards', () => {
	assert.throws(() => lintFiles([{ path: '/abs.yml', text: 'on: push\n' }]), {
		name: 'Error',
		message: 'file path "/abs.yml" is invalid: the path starts with "/"',
		help: 'give a path relative to the repository root',
	});
	assert.throws(() => lintFiles([{ path: '', text: 'on: push\n' }]), { name: 'Error', help: null });
	assert.throws(() => lintFiles([{ path: 7, text: 'on: push\n' }]), { name: 'Error' });
	const after = lintFiles([{
		path: WORKFLOW_PATH,
		text: `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: echo ok
`,
	}]);
	assert.deepStrictEqual(after.diagnostics, []);
	assert.deepStrictEqual(after.incompleteness, []);
	assert.deepStrictEqual(lintFiles([]).diagnostics, []);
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
	assert.strictEqual(native.status, 1, native.stderr);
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
	assert.deepStrictEqual(actual, expected);
});

const SETUP_NODE_COMMIT = '49933ea5288caeca8642d1e84afbd3f7d6820020';

test('lintFiles names the remote data it lacks and checks against the data its caller retrieved', () => {
	const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/setup-node@v4
        with:
          node_version: 24
`;
	const manifestOfSetupNodeText = `name: Setup Node.js environment
description: Set up Node.js
inputs:
  node-version:
    description: Version spec of the version to use
runs:
  using: node24
  main: dist/setup/index.js
`;
	const files = [{ path: WORKFLOW_PATH, text: workflow }];
	const commitOfSetupNode = { kind: 'commit-of-revision', owner: 'actions', repository: 'setup-node', gitRef: 'v4' };
	const manifestOfSetupNode = {
		kind: 'text-of-file',
		owner: 'actions',
		repository: 'setup-node',
		commit: SETUP_NODE_COMMIT,
		path: 'action.yml',
	};
	const withoutAnswers = lintFiles(files);
	assert.deepStrictEqual(withoutAnswers.unansweredRemoteRequests, [commitOfSetupNode]);
	assert.deepStrictEqual(noteKindsWithTheirTexts(withoutAnswers, workflow), [
		['analysis-incomplete', 'actions/setup-node@v4'],
	]);

	const commit = { ...commitOfSetupNode, retrieved: { kind: 'commit', commit: SETUP_NODE_COMMIT } };
	assert.deepStrictEqual(lintFiles(files, null, [commit]).unansweredRemoteRequests, [manifestOfSetupNode]);

	const manifest = { ...manifestOfSetupNode, retrieved: { kind: 'text', text: manifestOfSetupNodeText } };
	const complete = lintFiles(files, null, [commit, manifest]);
	assert.deepStrictEqual(complete.unansweredRemoteRequests, []);
	assert.deepStrictEqual(complete.incompleteness, []);
	assert.deepStrictEqual(findingsWithTheirTexts(complete, { [WORKFLOW_PATH]: workflow }), [
		[WORKFLOW_PATH, 'unknown-input', 'input-not-declared-by-action', 'node_version'],
	]);

	const failed = {
		...commitOfSetupNode,
		retrieved: { kind: 'retrieval-failed', detail: 'GitHub answered with status 403' },
	};
	const afterAFailure = lintFiles(files, null, [failed]);
	assert.deepStrictEqual(afterAFailure.unansweredRemoteRequests, []);
	assert.deepStrictEqual(noteKindsWithTheirTexts(afterAFailure, workflow), [
		['analysis-incomplete', 'actions/setup-node@v4'],
	]);
	assert.throws(() => lintFiles(files, null, [{ kind: 'surprise' }]), { name: 'Error' });
});

test('the browser package reports no ShellCheck finding without the rshellcheck plugin', () => {
	const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: |
          echo $HOME
`;
	const result = lintFiles([{ path: WORKFLOW_PATH, text: workflow }]);
	assert.deepStrictEqual(result.diagnostics.map(diagnostic => [diagnostic.rule, diagnostic.code]), []);
});

const WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE = `on: push
permissions: {}
jobs:
  build:
    runs-on: [self-hosted, linux, arm]
    steps:
      - uses: actions/setup-node@v4
        with:
          node-version: 16
`;
const CONFIGURATION_ON_GITHUB_COM = { path: '.github/actionlint.yaml', text: 'repository: { service: github.com }\n' };
const DATE_OF_THE_GO_RECORDING = new Date(Date.UTC(2026, 11, 8, 23, 30));

test('the date the host passes to lintFiles lets runner-support and runtime-lifecycle report', () => {
	const files = [{ path: WORKFLOW_PATH, text: WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE }];
	const lifecycleRules = result =>
		result.diagnostics
			.map(diagnostic => [diagnostic.rule, diagnostic.code])
			.filter(([rule]) => rule === 'runner-support' || rule === 'runtime-lifecycle');
	assert.deepStrictEqual(
		lifecycleRules(lintFiles(files, CONFIGURATION_ON_GITHUB_COM, null, DATE_OF_THE_GO_RECORDING)),
		[
			['runner-support', 'unsupported'],
			['runtime-lifecycle', 'support-ends'],
		],
	);
	assert.deepStrictEqual(lifecycleRules(lintFiles(files, CONFIGURATION_ON_GITHUB_COM)), []);
	assert.throws(() => lintFiles(files, null, null, new Date(Number.NaN)), {
		message: 'the assessment date is an invalid Date',
	});
});

test('the TypeScript declaration types lintFiles and its result', () => {
	const declaration = readFileSync(new URL('../pkg/actionlint_rs.d.ts', import.meta.url), 'utf8');
	for (
		const expected of [
			'export function lintFiles(\n\tfiles: ProjectFile[],\n\tconfiguration?: ProjectFile | null,\n\tretrievedRemoteData?: RetrievedRemoteData[] | null,\n\tassessmentDate?: Date | null,\n): LintResult;',
			'export interface ProjectFile {\n\tpath: string;\n\ttext: string;\n}',
			'export interface LintResult {\n\tcolumnUnit: ColumnUnitName;\n\tcomplete: boolean;\n\tincompleteness: IncompletenessNote[];\n\tdiagnostics: LintDiagnostic[];\n\truleDefects: RuleDefectReport[];\n\tunansweredRemoteRequests: RemoteRequest[];\n}',
			"export type ColumnUnitName = 'utf-16-code-units';",
			'export interface LintDiagnostic {\n\trule: string;\n\tcode: string;\n\tseverity: DiagnosticSeverity;\n\tmessage: string;\n\tcause: string | null;\n\thelp: string | null;\n\tlocation: SourceLocation;\n\tfoundInside: SourceLocation[];\n\treportedThrough: SourceLocation[];\n\tfixes: LintFix[];\n}',
			'export interface SourceLocation {\n\tfile: string | null;\n\tbyteSpan: ByteSpan;\n\tstart: SourcePosition | null;\n\tend: SourcePosition | null;\n}',
			"export type IncompletenessNote = { kind: 'analysis-incomplete'; reason: string; locations: SourceLocation[] } | {\n\tkind: 'unevaluated';\n\trules: string[];\n\treason: string;\n\tlocations: SourceLocation[];\n} | { kind: 'plugin-not-available-here'; plugin: string };",
		]
	) {
		assert.ok(declaration.includes(expected), expected);
	}
	assert.ok(!declaration.includes('lintText'));
	assert.ok(
		declaration.includes(
			'export class LanguageServer {\n\tfree(): void;\n\t[Symbol.dispose](): void;\n\thandleMessage(jsonText: string): string[];\n\thasScheduledAnalysis(): boolean;\n\tconstructor();\n\trunScheduledAnalysis(assessmentDate?: Date | null): string[];\n}',
		),
	);
});

const WORKSPACE_ADDRESS = 'file:///workspace/';

function languageServerSession() {
	const server = new LanguageServer();
	const received = [];
	const parsed = texts => received.push(...texts.map(text => JSON.parse(text)));
	return {
		server,
		send: message => parsed(server.handleMessage(JSON.stringify({ jsonrpc: '2.0', ...message }))),
		analyze: assessmentDate => parsed(server.runScheduledAnalysis(assessmentDate)),
		received: () => received.splice(0),
	};
}

function initializedSession() {
	const session = languageServerSession();
	session.send({
		id: 1,
		method: 'initialize',
		params: {
			processId: null,
			workspaceFolders: [{ uri: WORKSPACE_ADDRESS.slice(0, -1), name: 'workspace' }],
			capabilities: {
				workspace: { workspaceEdit: { documentChanges: true } },
				textDocument: { publishDiagnostics: { dataSupport: true } },
				experimental: { 'actionlint/analysisNotes': true },
			},
		},
	});
	const [initialized] = session.received();
	assert.deepStrictEqual(initialized.result.capabilities.renameProvider, { prepareProvider: true });
	session.send({ method: 'initialized', params: {} });
	return session;
}

function opened(session, path, text) {
	session.send({
		method: 'textDocument/didOpen',
		params: { textDocument: { uri: WORKSPACE_ADDRESS + path, languageId: 'yaml', version: 1, text } },
	});
}

test('the WebAssembly language server publishes the findings and notes lintFiles reports', () => {
	const files = [
		{
			path: WORKFLOW_PATH,
			text: `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: https://github.com/actions/checkout@v4
      - uses: ./actions/setup
        with:
          versoin: 1
`,
		},
		{
			path: 'actions/setup/action.yml',
			text: `name: Setup
description: Set up the tools
runs:
  using: composite
  steps:
    - run: echo setup
      shell: bash
`,
		},
	];
	const session = initializedSession();
	for (const file of files) opened(session, file.path, file.text);
	assert.strictEqual(session.server.hasScheduledAnalysis(), true);
	session.analyze();
	assert.strictEqual(session.server.hasScheduledAnalysis(), false);
	const messages = session.received();
	assert.deepStrictEqual(messages.map(message => message.method), [
		'textDocument/publishDiagnostics',
		'actionlint/analysisNotes',
	]);
	const published = messages[0].params;
	assert.deepStrictEqual([published.uri, published.version], [WORKSPACE_ADDRESS + WORKFLOW_PATH, 1]);
	const expected = lintFiles(files);
	assert.deepStrictEqual(
		published.diagnostics.map(diagnostic => [diagnostic.data.rule, diagnostic.code, diagnostic.data.help]),
		expected.diagnostics.map(diagnostic => [diagnostic.rule, diagnostic.code, diagnostic.help]),
	);
	assert.deepStrictEqual(
		published.diagnostics.map(diagnostic => diagnostic.range),
		expected.diagnostics.map(diagnostic => rangeOfTheLanguageServer(diagnostic.location)),
	);
	assert.deepStrictEqual(messages[1].params.notes, expected.incompleteness.map(noteOfTheLanguageServer));
});

test('the date the host passes to the WebAssembly language server lets runner-support and runtime-lifecycle report', () => {
	const publishedCodes = assessmentDate => {
		const session = initializedSession();
		opened(session, CONFIGURATION_ON_GITHUB_COM.path, CONFIGURATION_ON_GITHUB_COM.text);
		opened(session, WORKFLOW_PATH, WORKFLOW_WITH_A_RETIRED_RUNNER_AND_NODE_RELEASE);
		session.analyze(assessmentDate);
		return session
			.received()
			.filter(message => message.method === 'textDocument/publishDiagnostics')
			.filter(message => message.params.uri === WORKSPACE_ADDRESS + WORKFLOW_PATH)
			.map(message => message.params.diagnostics.map(diagnostic => [diagnostic.data.rule, diagnostic.code]));
	};
	assert.deepStrictEqual(publishedCodes(DATE_OF_THE_GO_RECORDING), [[
		['runner-support', 'unsupported'],
		['runtime-lifecycle', 'support-ends'],
	]]);
	assert.deepStrictEqual(publishedCodes(undefined), []);
});

function rangeOfTheLanguageServer(place) {
	const position = point => ({ line: point.line - 1, character: point.column - 1 });
	return { start: position(place.start), end: position(place.end) };
}

function noteOfTheLanguageServer(note) {
	if (note.locations === undefined) return note;
	return {
		...note,
		reason: note.reason.replace(' in .github/', ' in /workspace/.github/'),
		locations: note.locations.map(location => ({
			uri: WORKSPACE_ADDRESS + location.file,
			range: rangeOfTheLanguageServer(location),
		})),
	};
}

function positionOfTheText(text, searched) {
	const before = text.slice(0, text.indexOf(searched));
	return { line: before.split('\n').length - 1, character: before.length - before.lastIndexOf('\n') - 1 };
}

test('the WebAssembly language server renames an environment variable and refuses elsewhere', () => {
	const text = `on: push
permissions: {}
jobs:
  greet:
    runs-on: ubuntu-latest
    timeout-minutes: 5
    env:
      GREETING: hello
    steps:
      - run: echo "$GREETING"
`;
	const session = initializedSession();
	const uri = `${WORKSPACE_ADDRESS}.github/workflows/rename.yml`;
	opened(session, '.github/workflows/rename.yml', text);
	session.analyze();
	session.received();
	const greeting = positionOfTheText(text, 'GREETING');
	session.send({ id: 2, method: 'textDocument/prepareRename', params: { textDocument: { uri }, position: greeting } });
	assert.deepStrictEqual(
		session.received().map(message => [message.id, message.result.placeholder]),
		[[2, 'GREETING']],
	);
	session.send({
		id: 3,
		method: 'textDocument/rename',
		params: { textDocument: { uri }, position: greeting, newName: 'SALUTATION' },
	});
	assert.deepStrictEqual(
		session.received()[0].result.documentChanges.map(change => [
			change.textDocument,
			change.edits.map(edit => edit.newText),
		]),
		[[{ uri, version: 1 }, ['SALUTATION', 'SALUTATION']]],
	);
	session.send({
		id: 4,
		method: 'textDocument/prepareRename',
		params: { textDocument: { uri }, position: positionOfTheText(text, 'push') },
	});
	assert.deepStrictEqual(session.received(), [{ jsonrpc: '2.0', id: 4, result: null }]);
	session.send({
		id: 5,
		method: 'textDocument/rename',
		params: { textDocument: { uri }, position: greeting, newName: 'not a name' },
	});
	const [refused] = session.received();
	assert.deepStrictEqual([refused.id, refused.error.code, typeof refused.error.message], [5, -32803, 'string']);
});

const sharedRenames = ['environment-variable', 'job-id'].map(name => {
	const read = file => readFileSync(new URL(`./fixtures/rename/${name}/${file}`, import.meta.url), 'utf8');
	return {
		name,
		workflow: read('workflow.yml'),
		renamedWorkflow: read('renamed-workflow.yml'),
		expected: JSON.parse(read('rename.json')),
	};
});

function positionOfTheByte(text, byteOffset) {
	const before = Buffer.from(text).subarray(0, byteOffset).toString();
	return { line: before.split('\n').length - 1, character: before.length - before.lastIndexOf('\n') - 1 };
}

function byteOfThePosition(text, { line, character }) {
	const lines = text.split('\n');
	return Buffer.byteLength([...lines.slice(0, line), lines[line].slice(0, character)].join('\n'));
}

function withByteSpansReplaced(text, spans, replacement) {
	let bytes = Buffer.from(text);
	for (const { start, end } of spans.toReversed()) {
		bytes = Buffer.concat([bytes.subarray(0, start), Buffer.from(replacement), bytes.subarray(end)]);
	}
	return bytes.toString();
}

for (const { name, workflow, renamedWorkflow, expected } of sharedRenames) {
	const { path, symbol, newName, cursors, editedByteSpans, refusals } = expected;

	test(`DocumentSnapshot returns the shared ${name} rename edits`, () => {
		const snapshot = new DocumentSnapshot({ path, text: workflow });
		const placeOf = cursor => {
			const { line, character } = positionOfTheByte(workflow, cursor);
			return { line: line + 1, column: character + 1 };
		};
		for (const cursor of cursors) {
			const rename = snapshot.rename(workflow, placeOf(cursor), newName);
			assert.deepStrictEqual(
				[rename.columnUnit, rename.symbol, rename.name],
				['utf-16-code-units', symbol, expected.name],
			);
			assert.deepStrictEqual(rename.edits.map(edit => edit.location.byteSpan), editedByteSpans);
			assert.deepStrictEqual(new Set(rename.edits.map(edit => edit.replacement)), new Set([newName]));
		}
		assert.strictEqual(withByteSpansReplaced(workflow, editedByteSpans, newName), renamedWorkflow);
		for (const refusal of refusals) {
			assert.throws(
				() => snapshot.rename(workflow, placeOf(cursors[0]), refusal.newName),
				{ message: refusal.statement, help: refusal.help },
			);
		}
		assert.throws(
			() => snapshot.rename(renamedWorkflow, placeOf(cursors[0]), newName),
			{ message: `"${path}" changed after it was read`, help: 'make a DocumentSnapshot of the current text' },
		);
		assert.strictEqual(snapshot.rename(workflow, { line: 1, column: 1 }, newName), undefined);
		snapshot.free();
	});

	test(`the WebAssembly language server returns the shared ${name} rename edits before any check`, () => {
		const session = initializedSession();
		const textDocument = { uri: WORKSPACE_ADDRESS + path };
		opened(session, path, workflow);
		for (const cursor of cursors) {
			const position = positionOfTheByte(workflow, cursor);
			session.send({ id: 2, method: 'textDocument/rename', params: { textDocument, position, newName } });
			const [{ result }] = session.received();
			assert.deepStrictEqual(
				result.documentChanges[0].edits.map(({ range }) => ({
					start: byteOfThePosition(workflow, range.start),
					end: byteOfThePosition(workflow, range.end),
				})),
				editedByteSpans,
			);
		}
		assert.strictEqual(session.server.hasScheduledAnalysis(), true);
	});
}

test('a script on a runner of unknown platform is a unevaluated note with its rules', () => {
	const workflow = {
		path: WORKFLOW_PATH,
		text: `on: push
permissions: {}
jobs:
  test:
    runs-on: \${{ vars.RUNNER }}
    timeout-minutes: 5
    steps:
      - run: ./build.sh
`,
	};
	const result = lintFiles([workflow]);
	assert.deepStrictEqual(result.incompleteness.map(note => [note.kind, note.rules ?? [note.rule]]), [
		['unevaluated', ['executable-bit']],
	]);
	const session = initializedSession();
	opened(session, workflow.path, workflow.text);
	session.analyze();
	const notes = session.received().filter(message => message.method === 'actionlint/analysisNotes');
	assert.deepStrictEqual(notes.map(message => message.params.notes), [
		result.incompleteness.map(noteOfTheLanguageServer),
	]);
});

test('the WebAssembly language server treats its open files as the whole repository', () => {
	const session = initializedSession();
	opened(
		session,
		WORKFLOW_PATH,
		`name: Build
on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    timeout-minutes: 5
    steps:
      - uses: ./actions/absent
`,
	);
	session.analyze();
	const messages = session.received();
	assert.deepStrictEqual(
		messages
			.filter(message => message.method === 'textDocument/publishDiagnostics')
			.flatMap(message => message.params.diagnostics.map(diagnostic => diagnostic.data.rule)),
		['missing-local-action'],
	);
	assert.deepStrictEqual(
		messages
			.filter(message => message.method === 'actionlint/analysisNotes')
			.map(message => message.params.notes),
		[[]],
	);
});

test('the WebAssembly language server logs a message that is not JSON-RPC', () => {
	const session = languageServerSession();
	assert.deepStrictEqual(session.server.handleMessage('{').map(text => JSON.parse(text).method), ['window/logMessage']);
	assert.deepStrictEqual(session.server.runScheduledAnalysis(), []);
});
