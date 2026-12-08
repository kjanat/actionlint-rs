import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import {
	buildCommands,
	compareResults,
	discoverCorpus,
	parseOptions,
	parseOutput,
	reportExitCode,
	runProcess,
} from './compare.mjs';

const diagnostic = { message: 'bad expression', filepath: 'test.yml', line: 3, column: 4, kind: 'expression' };
const coverage = { complete: false, supported: ['expression'], unsupported: ['runner-label'] };
function output(implementation, diagnostics = [diagnostic], changes = {}) {
	return parseOutput({
		exitCode: diagnostics.length ? 1 : 0,
		signal: null,
		processError: null,
		stderr: '',
		stdout: JSON.stringify(implementation === 'go' ? diagnostics : { diagnostics, coverage }),
		...changes,
	}, implementation);
}

test('shared diagnostics match while raw API envelope remains incompatible', () => {
	const result = compareResults(output('go'), output('rust'));
	assert.equal(result.compatible, true);
	assert.equal(result.rawOutputCompatible, false);
});

for (
	const [field, value] of [
		['message', 'different'],
		['filepath', 'other.yml'],
		['line', 9],
		['column', 8],
		['kind', 'other'],
	]
) {
	test(`a changed diagnostic ${field} is a mismatch`, () => {
		assert.equal(compareResults(output('go'), output('rust', [{ ...diagnostic, [field]: value }])).compatible, false);
	});
}

test('missing unimplemented rule findings and diagnostic ordering remain mismatches', () => {
	const runner = { ...diagnostic, kind: 'runner-label', message: 'unknown runner' };
	assert.equal(compareResults(output('go', [diagnostic, runner]), output('rust')).compatible, false);
	assert.equal(
		compareResults(output('go', [diagnostic, runner]), output('rust', [runner, diagnostic])).compatible,
		false,
	);
});

test('exit codes and stderr must match independently of diagnostics', () => {
	assert.equal(compareResults(output('go'), output('rust', [diagnostic], { exitCode: 0 })).compatible, false);
	assert.equal(compareResults(output('go'), output('rust', [diagnostic], { stderr: 'warning' })).compatible, false);
});

test('invalid JSON, absent coverage and process failures cannot count as matches', () => {
	for (
		const changes of [
			{ stdout: '' },
			{ stdout: '{}' },
			{ stdout: JSON.stringify({ diagnostics: [diagnostic] }) },
			{ processError: 'spawn failed', exitCode: null },
			{ signal: 'SIGTERM', exitCode: null },
		]
	) {
		const result = output('rust', [diagnostic], changes);
		assert.ok(result.outputError);
		assert.equal(compareResults(output('go'), result).compatible, false);
	}
	const missing = runProcess(join(tmpdir(), 'actionlint-nonexistent-binary-for-test'), []);
	assert.ok(missing.processError);
	assert.equal(missing.exitCode, null);
	const { filepath: _, ...incomplete } = diagnostic;
	assert.ok(output('rust', [incomplete]).outputError);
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
			'find_project/.github/workflows/test.yaml',
			'realworld/dataset.zip',
			'config/projects/ok/.github/workflows/test.yaml',
			'err/.github/workflows/called-workflow.yml',
		];
		for (const file of files) {
			const path = join(directory, 'testdata', file);
			mkdirSync(join(path, '..'), { recursive: true });
			writeFileSync(path, 'not valid YAML: [');
		}
		const corpus = discoverCorpus(directory);
		assert.equal(corpus.testdataFileCount, 12);
		assert.equal(corpus.yamlFileCount, 10);
		assert.equal(corpus.workflowFileCount, 8);
		assert.equal(corpus.excludedYaml.length, 2);
		assert.equal(corpus.archivesNotExpanded.length, 1);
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
	for (const args of [['--rust-bin', 'custom-binary', '--no-build'], ['--no-build', '--rust-bin', 'custom-binary']]) {
		const options = parseOptions(args);
		assert.equal(options.build, false);
		assert.ok(options.rustBin.endsWith('custom-binary'));
	}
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
		assert.equal(options.rustBin, join(target, 'debug', `actionlint-rs${process.platform === 'win32' ? '.exe' : ''}`));
	} finally {
		if (before === undefined) delete process.env.CARGO_TARGET_DIR;
		else process.env.CARGO_TARGET_DIR = before;
	}
});
