import assert from 'node:assert/strict';

import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import {
	buildCommands,
	checkFailures,
	compareResults,
	comparisonInputs,
	CORPUS_DIRECTORY,
	corpusProjectDirectory,
	discoverCorpus,
	GO_ASSESSMENT_DATE,
	goArguments,
	goEnvironment,
	INPUT_CONFIGURATION_FILE_NAME,
	inputCommands,
	inputName,
	kindTally,
	namingTheInputConfiguration,
	parseOptions,
	parseOutput,
	projectFixtureDirectory,
	readGoRuleCorrespondences,
	reportExitCode,
	resolvedGoArguments,
	runProcess,
	rustConfiguration,
	writeInputFile,
	writeProjectFixture,
} from './compare.mjs';

const goDiagnostic = { message: 'Go wording', path: 'test.yml', start: { line: 3, column: 4 }, rule: 'expression' };
const rustDiagnostic = {
	rule: 'expression',
	code: 'unknown-context',
	severity: 'error',
	message: 'Rust wording',
	location: {
		file: 'test.yml',
		byte_span: { start: 20, end: 30 },
		start: { line: 3, column: 4 },
		end: { line: 3, column: 14 },
	},
	reported_through: [],
	fixes: [],
};
function output(implementation, diagnostics, changes = {}) {
	const document = implementation === 'go'
		? { status: 'problems-found', diagnostics: diagnostics ?? [goDiagnostic] }
		: {
			column_unit: 'unicode-scalar-values',
			complete: true,
			reasons_for_incompleteness: [],
			diagnostics: diagnostics ?? [rustDiagnostic],
			rule_defects: [],
		};
	return parseOutput({
		exitCode: 1,
		signal: null,
		processError: null,
		stderr: '',
		stdout: JSON.stringify(document),
		...changes,
	}, implementation);
}

const positionAndKind = ({ message: _message, code: _code, ...position }) => position;

test('file, line, column and kind match while messages differ', () => {
	const go = output('go');
	const rust = output('rust');
	assert.deepEqual(go.diagnostics, [{
		filepath: 'test.yml',
		line: 3,
		column: 4,
		kind: 'expression',
		message: 'Go wording',
	}]);
	assert.deepEqual(rust.diagnostics.map(positionAndKind), go.diagnostics.map(positionAndKind));
	assert.equal(rust.diagnostics[0].code, 'unknown-context');
	assert.equal(rust.diagnostics[0].message, 'Rust wording');
	assert.equal(rust.complete, true);
	const result = compareResults(go, rust);
	assert.equal(result.compatible, true);
	assert.deepEqual(result.reasons, []);
});

test('Go omits an empty path and diagnostic order does not matter', () => {
	const { path: _, ...withoutFile } = goDiagnostic;
	const later = { ...goDiagnostic, start: { line: 9, column: 4 } };
	assert.equal(output('go', [withoutFile]).diagnostics[0].filepath, '');
	const go = output('go', [later, goDiagnostic]);
	const rust = output('rust', [rustDiagnostic, {
		...rustDiagnostic,
		location: { file: 'test.yml', start: { line: 9, column: 4 } },
	}]);
	assert.equal(compareResults(go, rust).compatible, true);
});

for (
	const [field, goChange, rustChange] of [
		['filepath', { path: 'other.yml' }, { location: { ...rustDiagnostic.location, file: 'other.yml' } }],
		[
			'line',
			{ start: { line: 9, column: 4 } },
			{ location: { ...rustDiagnostic.location, start: { line: 9, column: 4 } } },
		],
		[
			'column',
			{ start: { line: 3, column: 8 } },
			{ location: { ...rustDiagnostic.location, start: { line: 3, column: 8 } } },
		],
		['kind', { rule: 'other' }, { rule: 'other' }],
	]
) {
	test(`a changed ${field} leaves one diagnostic unmatched on each side`, () => {
		const result = compareResults(output('go', [{ ...goDiagnostic, ...goChange }]), output('rust'));
		assert.equal(result.compatible, false);
		assert.equal(result.onlyGo.length, 1);
		assert.equal(result.onlyRust.length, 1);
		assert.deepEqual(result.reasons, ['1 diagnostics only from Go', '1 diagnostics only from Rust']);
		const mirrored = compareResults(output('go'), output('rust', [{ ...rustDiagnostic, ...rustChange }]));
		assert.equal(mirrored.compatible, false);
	});
}

test('a Rust help text stays with its statement and leaves the match to file, line, column and kind', () => {
	const rust = output('rust', [{ ...rustDiagnostic, help: 'Rust help' }]);
	assert.deepEqual(rust.diagnostics, [{
		filepath: 'test.yml',
		line: 3,
		column: 4,
		kind: 'expression',
		message: 'Rust wording',
		help: 'Rust help',
		code: 'unknown-context',
	}]);
	assert.equal(compareResults(output('go'), rust).compatible, true);
	assert.deepEqual(compareResults(output('go', []), rust).onlyRust, rust.diagnostics);
	assert.equal(
		output('rust', [{ ...rustDiagnostic, help: 3 }]).outputError,
		'Invalid diagnostic field types',
	);
});

test('a Go diagnostic code stays with the diagnostic and leaves the match to file, line, column and kind', () => {
	const go = output('go', [{ ...goDiagnostic, code: 'unknown-variable' }]);
	assert.deepEqual(go.diagnostics, [{
		filepath: 'test.yml',
		line: 3,
		column: 4,
		kind: 'expression',
		message: 'Go wording',
		code: 'unknown-variable',
	}]);
	assert.equal(compareResults(go, output('rust')).compatible, true);
	assert.equal(output('go', [{ ...goDiagnostic, code: 3 }]).outputError, 'Invalid diagnostic field types');
});

test('a Go rule pairs with the Rust rule and code that go_rule_correspondences.json lists for it at its position', () => {
	const dockerfile = { ...goDiagnostic, rule: 'invalid-dockerfile' };
	const rustCode = (code, location = rustDiagnostic.location) =>
		output('rust', [{ ...rustDiagnostic, rule: 'syntax-check', code, location }]);
	assert.deepEqual(
		readGoRuleCorrespondences().get('invalid-dockerfile'),
		[{ rule: 'syntax-check', code: 'container-image-without-docker-prefix' }],
	);
	const paired = compareResults(output('go', [dockerfile]), rustCode('container-image-without-docker-prefix'));
	assert.deepEqual([paired.compatible, paired.onlyGo, paired.onlyRust], [true, [], []]);
	const otherCode = compareResults(output('go', [dockerfile]), rustCode('unknown-key'));
	assert.deepEqual([otherCode.onlyGo.length, otherCode.onlyRust.length], [1, 1]);
	const otherPosition = compareResults(
		output('go', [dockerfile]),
		rustCode('container-image-without-docker-prefix', {
			...rustDiagnostic.location,
			start: { line: 3, column: 5 },
		}),
	);
	assert.deepEqual([otherPosition.onlyGo.length, otherPosition.onlyRust.length], [1, 1]);
	const wholeRule = compareResults(
		output('go', [{ ...goDiagnostic, rule: 'container-runner' }]),
		output('rust', [{ ...rustDiagnostic, rule: 'container-action-runner', code: 'any-code' }]),
	);
	assert.equal(wholeRule.compatible, true);
	assert.equal(output('rust', [{ ...rustDiagnostic, code: 3 }]).outputError, 'Invalid diagnostic field types');
});

test('a repeated diagnostic counts once per occurrence', () => {
	const result = compareResults(output('go', [goDiagnostic, goDiagnostic]), output('rust'));
	assert.equal(result.compatible, false);
	assert.deepEqual(result.onlyGo, [{
		filepath: 'test.yml',
		line: 3,
		column: 4,
		kind: 'expression',
		message: 'Go wording',
	}]);
	assert.deepEqual(result.onlyRust, []);
});

test('invalid JSON, a missing report envelope and process failures cannot count as matches', () => {
	for (
		const changes of [
			{ stdout: '' },
			{ stdout: '{}' },
			{ stdout: JSON.stringify({ diagnostics: [rustDiagnostic] }) },
			{ stdout: JSON.stringify({ complete: true, diagnostics: [{ rule: 'x', location: {} }] }) },
			{ processError: 'spawn failed', exitCode: null },
			{ signal: 'SIGTERM', exitCode: null },
		]
	) {
		const result = output('rust', undefined, changes);
		assert.ok(result.outputError);
		assert.equal(compareResults(output('go'), result).compatible, false);
	}
	assert.equal(output('go', undefined, { stdout: '{}' }).outputError, 'Expected the check report with diagnostics');
	assert.equal(output('go', [{ ...goDiagnostic, message: 3 }]).outputError, 'Invalid diagnostic field types');
	assert.deepEqual(compareResults(output('go', undefined, { stdout: '' }), output('rust')).reasons, [
		'Go output error: Unexpected end of JSON input',
	]);
	const missing = runProcess(join(tmpdir(), 'actionlint-nonexistent-binary-for-test'), []);
	assert.ok(missing.processError);
	assert.equal(missing.exitCode, null);
});

test('unmatched kinds are tallied per side, most frequent first', () => {
	const results = [
		{ comparison: { onlyGo: [{ kind: 'a' }, { kind: 'b' }], onlyRust: [] } },
		{ comparison: { onlyGo: [{ kind: 'b' }], onlyRust: [{ kind: 'c' }] } },
	];
	assert.deepEqual(kindTally(results, 'onlyGo'), [['b', 2], ['a', 1]]);
	assert.deepEqual(kindTally(results, 'onlyRust'), [['c', 1]]);
});

test('corpus counts separate all files, YAML and workflow inputs including malformed/hidden files', () => {
	const directory = mkdtempSync(join(tmpdir(), 'actionlint-corpus-'));
	try {
		const files = [
			'ok/clean.yaml',
			'err/broken.yaml',
			'err/broken.out',
			'examples/sample.yml',
			'examples/.github/actions/a/action.yml',
			'config/ok.yml',
			'projects/example/workflows/test.yml',
			'projects/example/reusable/broken.yaml',
			'repositories/release.yml',
			'realworld/dataset.zip',
			'config/projects/ok/.github/workflows/test.yaml',
			'err/.github/workflows/called-workflow.yml',
		];
		for (const file of files) {
			const path = join(directory, CORPUS_DIRECTORY, file);
			mkdirSync(join(path, '..'), { recursive: true });
			writeFileSync(path, 'not valid YAML: [');
		}
		const corpus = discoverCorpus(directory);
		assert.equal(corpus.testdataFileCount, 12);
		assert.equal(corpus.yamlFileCount, 10);
		assert.equal(corpus.workflowFileCount, 8);
		assert.equal(corpus.excludedYaml.length, 2);
		assert.equal(corpus.archivesNotExpanded.length, 1);
		assert.equal(discoverCorpus(join(directory, 'missing')).testdataFileCount, 0);
	} finally {
		rmSync(directory, { recursive: true, force: true });
	}
});

test('strict mode fails all mismatches and output failures fail even without strict mode', () => {
	const report = (mismatches, outputFailures = 0) => ({ summary: { mismatches, outputFailures } });
	assert.equal(reportExitCode(report(1), true), 1);
	assert.equal(reportExitCode(report(1), false), 0);
	assert.equal(reportExitCode(report(0), true), 0);
	assert.equal(reportExitCode(report(1, 1), false), 2);
	assert.equal(reportExitCode(report(1, 1), true), 2);
});

test('custom Rust binaries cannot be falsely reported as rebuilt', () => {
	assert.throws(() => parseOptions(['--rust-bin', 'stale-binary']), /requires --no-build/);
	assert.throws(() => parseOptions(['--report']), /Missing value for --report/);
	assert.throws(() => parseOptions(['--surprise']), /Unknown argument: --surprise/);
	assert.deepEqual(parseOptions(['--help']), { help: true });
	for (const args of [['--rust-bin', 'custom-binary', '--no-build'], ['--no-build', '--rust-bin', 'custom-binary']]) {
		const options = parseOptions(args);
		assert.equal(options.build, false);
		assert.ok(options.rustBin.endsWith('custom-binary'));
	}
	const options = parseOptions(['--corpus', '--strict']);
	assert.equal(options.corpus, true);
	assert.equal(options.strict, true);
});

test('Cargo target directory is explicit even with inherited CARGO_TARGET_DIR', () => {
	const before = process.env.CARGO_TARGET_DIR;
	try {
		process.env.CARGO_TARGET_DIR = join(tmpdir(), 'unrelated-cargo-target');
		const options = parseOptions([]);
		const [, args] = buildCommands(options).find(([command]) => command === 'cargo');
		const target = args[args.indexOf('--target-dir') + 1];
		assert.ok(args.includes('--target-dir'));
		assert.notEqual(target, process.env.CARGO_TARGET_DIR);
		assert.equal(options.rustBin, join(target, 'debug', `actionlint${process.platform === 'win32' ? '.exe' : ''}`));
	} finally {
		if (before === undefined) delete process.env.CARGO_TARGET_DIR;
		else process.env.CARGO_TARGET_DIR = before;
	}
});

test('the Go build runs in the reference checkout through go -C', () => {
	const options = parseOptions(['--reference', 'checkout']);
	const [, args] = buildCommands(options).find(([command]) => command === 'go');
	assert.deepEqual(args.slice(0, 3), ['build', '-C', options.reference]);
});

test('both implementations read the same input name and run offline with external tools disabled', () => {
	const options = parseOptions(['--no-build', '--go-bin', 'go-actionlint', '--rust-bin', 'rust-actionlint']);
	const plain = inputCommands(options, { configPath: null }, 'inputs/0/a.yml', 'inputs/0/actionlint.yaml');
	assert.deepEqual(plain.go[1], [
		'check',
		'--offline',
		'--no-tools',
		'--as-of',
		GO_ASSESSMENT_DATE,
		'--runner-as-of',
		GO_ASSESSMENT_DATE,
		'--quiet',
		'--output-format',
		'json',
		'--no-config',
		'--stdin-filename',
		'inputs/0/a.yml',
		'-',
	]);
	assert.deepEqual(plain.rust[1], [
		'check',
		'--format',
		'json',
		'--offline',
		'--cache-directory',
		'cache',
		'--config',
		'inputs/0/actionlint.yaml',
		'inputs/0/a.yml',
	]);
	const configured = inputCommands(options, { configPath: '/c.yml' }, 'inputs/1/a.yml', 'inputs/1/actionlint.yaml');
	assert.deepEqual(configured.go[1].slice(-5), ['--config', '/c.yml', '--stdin-filename', 'inputs/1/a.yml', '-']);
	assert.equal(goEnvironment('/empty').XDG_CACHE_HOME, '/empty');
	assert.equal(goEnvironment('/empty').XDG_CONFIG_HOME, '/empty');
	assert.equal(inputName('bounded/clean.yml'), 'inputs/bounded/clean.yml');
	assert.equal(rustConfiguration(null), '{}\n');
	const fixtureConfiguration = 'lint:\n  rules:\n    suspicious:\n      coercion: on\n';
	assert.equal(rustConfiguration(fixtureConfiguration), fixtureConfiguration);
});

test('the inputs are the bounded fixtures, and the corpus when asked', () => {
	const options = parseOptions(['--no-build']);
	const bounded = comparisonInputs(options.reference, false);
	assert.ok(bounded.every((input) => input.id.startsWith('bounded/')));
	assert.ok(bounded.some((input) => input.configPath !== null));
	const all = comparisonInputs(options.reference, true);
	assert.equal(all.length, bounded.length + discoverCorpus(options.reference).workflowFileCount);
	assert.ok(all.slice(bounded.length).every((input) => input.configPath === null));
	const corpusInput = all.find((input) => input.id === `${CORPUS_DIRECTORY}/err/no_local_action_found.yaml`);
	assert.deepEqual(corpusInput.project, {
		id: `${CORPUS_DIRECTORY}/err`,
		path: join(options.reference, CORPUS_DIRECTORY, 'err'),
		subdirectory: '.github',
	});
});

test('a corpus input brings the project directory that the Go fixture test loads', () => {
	assert.deepEqual(corpusProjectDirectory(`${CORPUS_DIRECTORY}/projects/calls/workflows/test.yaml`), {
		directory: `${CORPUS_DIRECTORY}/projects/calls`,
		subdirectory: null,
	});
	for (const directory of ['ok', 'examples', 'err']) {
		assert.deepEqual(corpusProjectDirectory(`${CORPUS_DIRECTORY}/${directory}/single.yaml`), {
			directory: `${CORPUS_DIRECTORY}/${directory}`,
			subdirectory: '.github',
		});
	}
	assert.equal(corpusProjectDirectory(`${CORPUS_DIRECTORY}/bench/single.yaml`), null);
	assert.equal(corpusProjectDirectory(`${CORPUS_DIRECTORY}/projects/calls`), null);
	assert.equal(corpusProjectDirectory('single.yaml'), null);
});

test('fixture Go arguments come before the standard input name, and a fixture: argument names a fixture file', () => {
	assert.deepEqual(goArguments(null, 'inputs/a.yml', ['--runner-as-of', '2026-06-01']).slice(-6), [
		'--no-config',
		'--runner-as-of',
		'2026-06-01',
		'--stdin-filename',
		'inputs/a.yml',
		'-',
	]);
	const [snapshot, plain] = resolvedGoArguments({ goArguments: ['fixture:go-codes/runner-label/snapshot.json', '-q'] });
	assert.ok(snapshot.endsWith('/tests/fixtures/go-codes/runner-label/snapshot.json'));
	assert.equal(plain, '-q');
	assert.deepEqual(resolvedGoArguments({}), []);
});

test('a fixture under .github/workflows or an action manifest brings its directory to the Go run as a project', () => {
	assert.equal(
		projectFixtureDirectory('go-codes/workflow-call/call/.github/workflows/caller.yml'),
		'go-codes/workflow-call/call',
	);
	assert.equal(projectFixtureDirectory('go-codes/shell-name/invalid-option-value.yml'), null);
	assert.equal(
		projectFixtureDirectory('go-codes/missing-file/missing-file/action.yml'),
		'go-codes/missing-file/missing-file',
	);
	assert.equal(projectFixtureDirectory('go-codes/action-runtime/x/action.yaml'), 'go-codes/action-runtime/x');
	assert.equal(projectFixtureDirectory('action.yml'), null);
	const directory = mkdtempSync(join(tmpdir(), 'actionlint-project-fixture-'));
	try {
		const project = join(directory, 'fixture');
		mkdirSync(join(project, '.github/workflows'), { recursive: true });
		writeFileSync(join(project, '.github/workflows/callee.yml'), 'on: workflow_call\n');
		const run = join(directory, 'run');
		writeProjectFixture(run, { project: { id: 'bounded/call', path: project } });
		const copied = join(run, 'inputs/bounded/call');
		assert.equal(readFileSync(join(copied, '.github/workflows/callee.yml'), 'utf8'), 'on: workflow_call\n');
		assert.equal(readFileSync(join(copied, '.git'), 'utf8'), '');
		writeProjectFixture(run, { id: 'bounded/alone.yml' });
		const corpus = join(directory, 'corpus');
		mkdirSync(join(corpus, '.github/actions/a'), { recursive: true });
		writeFileSync(join(corpus, '.github/actions/a/action.yml'), 'name: a\n');
		writeFileSync(join(corpus, 'other.yaml'), 'on: push\n');
		writeProjectFixture(run, { project: { id: 'testdata/err', path: corpus, subdirectory: '.github' } });
		const copiedCorpus = join(run, 'inputs/testdata/err');
		assert.equal(readFileSync(join(copiedCorpus, '.github/actions/a/action.yml'), 'utf8'), 'name: a\n');
		assert.equal(existsSync(join(copiedCorpus, 'other.yaml')), false);
		assert.equal(readFileSync(join(copiedCorpus, '.git'), 'utf8'), '');
		writeProjectFixture(run, {
			project: { id: 'testdata/ok', path: join(directory, 'missing'), subdirectory: '.github' },
		});
		assert.equal(readFileSync(join(run, 'inputs/testdata/ok/.git'), 'utf8'), '');
		writeInputFile(run, 'inputs/testdata/ok/single.yaml', 'on: push\n');
		assert.equal(readFileSync(join(run, 'inputs/testdata/ok/single.yaml'), 'utf8'), 'on: push\n');
	} finally {
		rmSync(directory, { recursive: true, force: true });
	}
});

test('every input where actionlint check exits with neither 0 nor 1 is listed as a failure', () => {
	const result = (id, exitCode, signal, stderr) => ({ id, rust: { exitCode, signal, stderr } });
	assert.deepEqual(
		checkFailures([
			result('clean', 0, null, ''),
			result('findings', 1, null, ''),
			result('operational', 2, null, './: is a directory\n'),
			result('panic', 101, null, "thread 'main' panicked\n"),
			result('killed', null, 'SIGKILL', ''),
		]),
		[
			{ id: 'operational', exitCode: 2, signal: null, stderr: './: is a directory' },
			{ id: 'panic', exitCode: 101, signal: null, stderr: "thread 'main' panicked" },
			{ id: 'killed', exitCode: null, signal: 'SIGKILL', stderr: '' },
		],
	);
});

test('actionlint check neither fails nor panics on any upstream corpus workflow', () => {
	const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
	const options = parseOptions(['--no-build']);
	const corpus = discoverCorpus(options.reference);
	assert.ok(corpus.workflowFileCount > 300, `${corpus.workflowFileCount} corpus workflows found`);
	const directory = mkdtempSync(join(tmpdir(), 'actionlint-corpus-check-'));
	try {
		const results = corpus.workflowFiles.map((path) => ({
			id: path.slice(root.length + 1),
			rust: runProcess(options.rustBin, [
				'check',
				'--offline',
				'--no-config',
				'--cache-directory',
				join(directory, 'cache'),
				'--format',
				'json',
				path,
			], { cwd: directory }),
		}));
		assert.deepEqual(checkFailures(results), []);
	} finally {
		rmSync(directory, { recursive: true, force: true });
	}
});

test('a finding in the configuration file of an input takes one name on both sides', () => {
	const inTheInput = { filepath: 'inputs/a.yml', line: 1, column: 1, kind: 'events', message: 'text' };
	const goFinding = { ...inTheInput, filepath: '/repository/tests/fixtures/a.config.yml' };
	const rustFinding = { ...inTheInput, filepath: 'configurations/0.yaml' };
	const go = namingTheInputConfiguration(
		{ diagnostics: [inTheInput, goFinding], outputError: null },
		'/repository/tests/fixtures/a.config.yml',
	);
	const rust = namingTheInputConfiguration(
		{ diagnostics: [inTheInput, rustFinding], outputError: null },
		'configurations/0.yaml',
	);
	assert.deepEqual(go.diagnostics, [inTheInput, { ...inTheInput, filepath: INPUT_CONFIGURATION_FILE_NAME }]);
	assert.deepEqual(rust.diagnostics, go.diagnostics);
	assert.equal(compareResults(go, rust).compatible, true);
	const failed = { diagnostics: null, outputError: 'Process did not complete normally' };
	assert.deepEqual(namingTheInputConfiguration(failed, null), failed);
});
