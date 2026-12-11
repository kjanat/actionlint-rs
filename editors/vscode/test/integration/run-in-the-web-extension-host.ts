import { runTests } from '@vscode/test-web';
import { fileURLToPath } from 'node:url';

const extensionDirectory = fileURLToPath(new URL('../../', import.meta.url));

Reflect.deleteProperty(process.env, 'WAYLAND_DISPLAY');

await runTests({
	browserType: 'chromium',
	browserOptions: ['--ozone-platform=x11'],
	headless: true,
	quality: 'stable',
	extensionDevelopmentPath: extensionDirectory,
	extensionTestsPath: fileURLToPath(
		new URL('../../dist-integration-tests/web-extension-host-suite.cjs', import.meta.url),
	),
	folderPath: fileURLToPath(new URL('../fixtures/workspace-with-a-defective-workflow', import.meta.url)),
	testRunnerDataDir: fileURLToPath(new URL('../../.vscode-test-web', import.meta.url)),
	printServerLog: false,
});
