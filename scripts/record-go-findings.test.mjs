import assert from 'node:assert/strict';

import { createHash } from 'node:crypto';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { INPUT_CONFIGURATION_FILE_NAME } from './compare.mjs';
import {
	goActionlintCommit,
	goPackageAddress,
	pinnedCommit,
	recordedFinding,
	recordedInput,
	repositoryPath,
} from './record-go-findings.mjs';

const diagnostic = { filepath: 'inputs/bounded/a.yml', line: 2, column: 3, kind: 'events', message: 'text' };

test('the pinned commit comes from the upstream/actionlint entry of mise.toml', () => {
	const commit = '603c16478d8ab8e98119a4743af5b6a55dbcae88';
	assert.equal(
		pinnedCommit(
			`[bootstrap.repos]\n"upstream/actionlint" = {\n  url = "https://github.com/kjanat/actionlint.git",\n  ref = "${commit}",\n}\n"upstream/other" = { ref = "${
				'1'.repeat(40)
			}" }\n`,
		),
		commit,
	);
	assert.throws(() => pinnedCommit('[tools]\n'), /pins no commit/);
});

test('the Go package comes from the commit in GO_ACTIONLINT_MASTER_COMMIT', () => {
	const commit = 'bbe1a8de482b8d8cb405d743b256fa4c06b74558';
	assert.equal(goActionlintCommit({ GO_ACTIONLINT_MASTER_COMMIT: commit }), commit);
	assert.equal(goPackageAddress(commit), `https://pkg.pr.new/@kjanat/actionlint@${commit}`);
	assert.throws(() => goActionlintCommit({}), /GO_ACTIONLINT_MASTER_COMMIT holds no commit/);
	assert.throws(() => goActionlintCommit({ GO_ACTIONLINT_MASTER_COMMIT: 'master' }), /holds no commit/);
});

const inputWithoutConfiguration = { name: 'inputs/bounded/a.yml', configurationPath: null };

test('a finding in the input omits its file, and a finding elsewhere keeps it', () => {
	assert.deepEqual(recordedFinding(diagnostic, inputWithoutConfiguration, '/run'), {
		line: 2,
		column: 3,
		rule: 'events',
		message: 'text',
	});
	assert.deepEqual(recordedFinding({ ...diagnostic, filepath: 'other.yml' }, inputWithoutConfiguration, '/run'), {
		file: 'other.yml',
		line: 2,
		column: 3,
		rule: 'events',
		message: 'text',
	});
});

test('a finding in the configuration file of the input takes the name both sides compare', () => {
	const configured = { name: 'inputs/bounded/a.yml', configurationPath: '/repository/tests/fixtures/a.config.yml' };
	assert.deepEqual(
		recordedFinding({ ...diagnostic, filepath: '/repository/tests/fixtures/a.config.yml' }, configured, '/run'),
		{ file: INPUT_CONFIGURATION_FILE_NAME, line: 2, column: 3, rule: 'events', message: 'text' },
	);
	assert.deepEqual(recordedFinding(diagnostic, configured, '/run'), {
		line: 2,
		column: 3,
		rule: 'events',
		message: 'text',
	});
});

test('a finding keeps its Go code, and its message names input paths without the run directory', () => {
	assert.deepEqual(
		recordedFinding(
			{ ...diagnostic, code: 'missing-file', message: 'file "x" does not exist in "/run/inputs/bounded"' },
			inputWithoutConfiguration,
			'/run',
		),
		{
			line: 2,
			column: 3,
			rule: 'events',
			code: 'missing-file',
			message: 'file "x" does not exist in "inputs/bounded"',
		},
	);
});

test('a recorded input holds repository paths and the hashes of its texts', () => {
	const directory = mkdtempSync(join(tmpdir(), 'actionlint-record-go-findings-'));
	try {
		const source = join(directory, 'a.yml');
		const configuration = join(directory, 'c.yml');
		writeFileSync(source, 'on: push\n');
		writeFileSync(configuration, 'x: 1\n');
		const sha256 = (text) => createHash('sha256').update(text).digest('hex');
		const plain = recordedInput({ id: 'bounded/a.yml', path: source, configPath: null }, [diagnostic], '/run');
		assert.equal(plain.source, repositoryPath(source));
		assert.equal(plain.source_sha256, sha256('on: push\n'));
		assert.equal(plain.configuration, null);
		assert.equal(plain.configuration_sha256, null);
		assert.deepEqual(plain.findings, [{ line: 2, column: 3, rule: 'events', message: 'text' }]);
		const configured = recordedInput({ id: 'bounded/a.yml', path: source, configPath: configuration }, [], '/run');
		assert.equal(configured.fixture_go_arguments, undefined);
		const withArguments = recordedInput(
			{ id: 'bounded/a.yml', path: source, configPath: null, goArguments: ['--runner-as-of', '2026-06-01'] },
			[],
			'/run',
		);
		assert.deepEqual(withArguments.fixture_go_arguments, ['--runner-as-of', '2026-06-01']);
		assert.equal(configured.configuration, repositoryPath(configuration));
		assert.equal(configured.configuration_sha256, sha256('x: 1\n'));
	} finally {
		rmSync(directory, { recursive: true, force: true });
	}
});
