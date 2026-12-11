import assert from 'node:assert/strict';
import test from 'node:test';
import type { BinaryLookupResult } from '../../src/node/binary-lookup.ts';
import { chosenLanguageServer } from '../../src/node/language-server-choice.ts';

const FOUND: BinaryLookupResult = {
	kind: 'found',
	candidate: { origin: 'path-variable', path: '/usr/bin/actionlint' },
	version: '0.4.0',
	rejected: [{
		candidate: { origin: 'setting', path: '/missing/actionlint' },
		reason: { kind: 'not-an-executable-file' },
	}],
};

function lookUpCounting(result: BinaryLookupResult) {
	const lookups = { count: 0 };
	return {
		lookups,
		lookUp: () => {
			lookups.count += 1;
			return Promise.resolve(result);
		},
	};
}

test('an untrusted workspace gets the WebAssembly server without a binary lookup', async () => {
	const { lookups, lookUp } = lookUpCounting(FOUND);
	assert.deepStrictEqual(await chosenLanguageServer({ isTrusted: false, folderSchemes: ['file'] }, lookUp), {
		server: { kind: 'webassembly-worker', reason: 'untrusted-workspace' },
		rejected: [],
	});
	assert.deepStrictEqual(lookups.count, 0);
});

test('a workspace with a folder on a virtual file system gets the WebAssembly server', async () => {
	const { lookups, lookUp } = lookUpCounting(FOUND);
	assert.deepStrictEqual(
		await chosenLanguageServer({ isTrusted: true, folderSchemes: ['file', 'vscode-vfs'] }, lookUp),
		{ server: { kind: 'webassembly-worker', reason: 'virtual-workspace' }, rejected: [] },
	);
	assert.deepStrictEqual(lookups.count, 0);
});

test('a trusted workspace on disk gets the binary the lookup found, or the WebAssembly server without one', async () => {
	assert.deepStrictEqual(
		await chosenLanguageServer({ isTrusted: true, folderSchemes: ['file'] }, lookUpCounting(FOUND).lookUp),
		{
			server: {
				kind: 'native-binary',
				executablePath: '/usr/bin/actionlint',
				origin: 'path-variable',
				version: '0.4.0',
			},
			rejected: FOUND.rejected,
		},
	);
	const notFound: BinaryLookupResult = { kind: 'not-found', rejected: FOUND.rejected };
	assert.deepStrictEqual(
		await chosenLanguageServer({ isTrusted: true, folderSchemes: [] }, lookUpCounting(notFound).lookUp),
		{
			server: { kind: 'webassembly-worker', reason: 'no-native-binary' },
			rejected: FOUND.rejected,
		},
	);
});
