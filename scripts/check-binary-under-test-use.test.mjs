import assert from 'node:assert/strict';
import test from 'node:test';
import { waysAroundTheUserCacheHomeIn } from './check-binary-under-test-use.mjs';

test('a test source that starts the binary itself or drops its cache home is reported by line', () => {
	const rustSource = [
		'let output = actionlint_command().arg("check").output();',
		'let binary = env!("CARGO_BIN_EXE_actionlint");',
		'command.env_remove("HOME");',
		'command.env_remove("XDG_CACHE_HOME").env_clear();',
		'command.env_remove("NO_COLOR");',
	].join('\n');
	assert.deepStrictEqual(waysAroundTheUserCacheHomeIn(rustSource), [
		{ line: 2, problem: 'starts the binary without actionlint_command()' },
		{ line: 3, problem: 'removes HOME from the binary under test' },
		{ line: 4, problem: 'removes XDG_CACHE_HOME from the binary under test' },
		{ line: 4, problem: 'clears the environment of the binary under test' },
	]);
});

test('a test source that starts the binary through actionlint_command is clean', () => {
	assert.deepStrictEqual(
		waysAroundTheUserCacheHomeIn('actionlint_command().env("ACTIONLINT_CONFIG", path).output()'),
		[],
	);
});
