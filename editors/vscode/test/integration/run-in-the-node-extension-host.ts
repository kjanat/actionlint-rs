import { runTests } from '@vscode/test-electron';
import { chmod, cp, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BINARY_THAT_FAILS_TO_SERVE_VARIABLE, BINARY_UNDER_TEST_VARIABLE } from './binary-under-test.ts';

const extensionDirectory = fileURLToPath(new URL('../../', import.meta.url));
const binary = fileURLToPath(new URL('../../../../target/debug/actionlint', import.meta.url));
const temporary = await mkdtemp(join(tmpdir(), 'actionlint-vscode-node-host-'));
const workspace = join(temporary, 'workspace');
const binaryThatFailsToServe = join(temporary, 'actionlint-that-prints-a-version-only');

Reflect.deleteProperty(process.env, 'WAYLAND_DISPLAY');

try {
	await cp(fileURLToPath(new URL('../fixtures/workspace-with-a-defective-workflow', import.meta.url)), workspace, {
		recursive: true,
	});
	await writeFile(binaryThatFailsToServe, '#!/bin/sh\necho 0.0.0\n');
	await chmod(binaryThatFailsToServe, 0o755);
	await runTests({
		version: 'stable',
		cachePath: fileURLToPath(new URL('../../.vscode-test', import.meta.url)),
		extensionDevelopmentPath: extensionDirectory,
		extensionTestsPath: fileURLToPath(
			new URL('../../dist-integration-tests/node-extension-host-suite.cjs', import.meta.url),
		),
		extensionTestsEnv: {
			[BINARY_UNDER_TEST_VARIABLE]: binary,
			[BINARY_THAT_FAILS_TO_SERVE_VARIABLE]: binaryThatFailsToServe,
			PATH: dirname(process.execPath),
			XDG_CACHE_HOME: join(temporary, 'cache'),
		},
		launchArgs: [
			workspace,
			'--ozone-platform=x11',
			'--disable-extensions',
			'--disable-workspace-trust',
			'--user-data-dir',
			join(temporary, 'user-data'),
		],
	});
} finally {
	await rm(temporary, { recursive: true, force: true });
}
