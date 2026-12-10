import assert from 'node:assert/strict';
import test from 'node:test';
import {
	type BinaryCandidate,
	binaryCandidates,
	type BinaryLookupEnvironment,
	describedRejection,
	lookUpBinary,
	type VersionCommandOutcome,
} from '../../src/node/binary-lookup.ts';

const GO_ACTIONLINT_VERSION = '1.7.7\ninstalled by downloading from release page\nbuilt with go1.24.0 compiler\n';

function environmentWith(
	files: Readonly<Record<string, VersionCommandOutcome>>,
	overrides: Partial<BinaryLookupEnvironment> = {},
): BinaryLookupEnvironment {
	return {
		configuredPath: undefined,
		extensionDirectory: '/extensions/actionlint-rs',
		pathVariable: '/usr/local/bin:/usr/bin',
		platform: 'linux',
		isExecutableFile: path => Promise.resolve(Object.hasOwn(files, path)),
		versionOf: path => {
			const outcome = files[path];
			if (outcome === undefined) throw new Error(`${path} was run without being a file`);
			return Promise.resolve(outcome);
		},
		...overrides,
	};
}

test('the candidates are the setting, the bundled binary and each PATH directory once, in that order', () => {
	assert.deepStrictEqual(
		binaryCandidates(
			environmentWith(
				{},
				{ configuredPath: '/opt/actionlint/actionlint', pathVariable: '/usr/local/bin::/usr/bin:/usr/local/bin' },
			),
		),
		[
			{ origin: 'setting', path: '/opt/actionlint/actionlint' },
			{ origin: 'bundled-with-the-extension', path: '/extensions/actionlint-rs/server/actionlint' },
			{ origin: 'path-variable', path: '/usr/local/bin/actionlint' },
			{ origin: 'path-variable', path: '/usr/bin/actionlint' },
		],
	);
	assert.deepStrictEqual(
		binaryCandidates(
			environmentWith(
				{},
				{
					configuredPath: '  ',
					extensionDirectory: 'C:\\extensions\\actionlint-rs',
					pathVariable: 'C:\\tools;C:\\Windows',
					platform: 'win32',
				},
			),
		),
		[
			{ origin: 'bundled-with-the-extension', path: 'C:\\extensions\\actionlint-rs\\server\\actionlint.exe' },
			{ origin: 'path-variable', path: 'C:\\tools\\actionlint.exe' },
			{ origin: 'path-variable', path: 'C:\\Windows\\actionlint.exe' },
		],
	);
});

test('the lookup passes over the Go actionlint on PATH and takes the next actionlint-rs', async () => {
	const result = await lookUpBinary(environmentWith({
		'/usr/local/bin/actionlint': { kind: 'printed', standardOutput: GO_ACTIONLINT_VERSION },
		'/usr/bin/actionlint': { kind: 'printed', standardOutput: '0.4.0\n' },
	}));
	assert.deepStrictEqual(result, {
		kind: 'found',
		candidate: { origin: 'path-variable', path: '/usr/bin/actionlint' },
		version: '0.4.0',
		rejected: [{
			candidate: { origin: 'path-variable', path: '/usr/local/bin/actionlint' },
			reason: { kind: 'another-implementation', firstLineOfTheVersion: '1.7.7' },
		}],
	});
});

test('the binary bundled with the extension wins over PATH', async () => {
	const result = await lookUpBinary(environmentWith({
		'/extensions/actionlint-rs/server/actionlint': { kind: 'printed', standardOutput: '0.4.0\n' },
		'/usr/bin/actionlint': { kind: 'printed', standardOutput: '0.3.0\n' },
	}));
	assert.deepStrictEqual(result, {
		kind: 'found',
		candidate: { origin: 'bundled-with-the-extension', path: '/extensions/actionlint-rs/server/actionlint' },
		version: '0.4.0',
		rejected: [],
	});
});

test('a configured path that is missing or fails is reported and the lookup goes on', async () => {
	const missing = await lookUpBinary(environmentWith({}, { configuredPath: '/missing/actionlint' }));
	assert.deepStrictEqual(missing, {
		kind: 'not-found',
		rejected: [{
			candidate: { origin: 'setting', path: '/missing/actionlint' },
			reason: { kind: 'not-an-executable-file' },
		}],
	});
	const failing = await lookUpBinary(
		environmentWith(
			{
				'/broken/actionlint': { kind: 'failed', detail: 'spawn EACCES' },
				'/usr/bin/actionlint': { kind: 'printed', standardOutput: '0.4.0\n' },
			},
			{ configuredPath: '/broken/actionlint' },
		),
	);
	assert.deepStrictEqual(failing.rejected.map(describedRejection), [
		'/broken/actionlint --version failed: spawn EACCES',
	]);
	assert.deepStrictEqual(failing.kind, 'found');
});

test('a rejection names the binary and why it was passed over', () => {
	const candidate: BinaryCandidate = { origin: 'path-variable', path: '/usr/bin/actionlint' };
	assert.deepStrictEqual(
		[
			describedRejection({ candidate, reason: { kind: 'not-an-executable-file' } }),
			describedRejection({ candidate, reason: { kind: 'another-implementation', firstLineOfTheVersion: '1.7.7' } }),
		],
		[
			'/usr/bin/actionlint is not an executable file',
			'/usr/bin/actionlint is another actionlint, its version reads "1.7.7"',
		],
	);
});
