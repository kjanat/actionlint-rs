import { defineConfig, type UserConfig } from 'tsdown';

const commonOptions = {
	deps: { neverBundle: ['vscode'], onlyBundle: false },
	outDir: 'dist-integration-tests',
	clean: false,
	format: 'cjs',
	failOnWarn: true,
	logLevel: 'warn',
} satisfies UserConfig;

export default defineConfig([
	{
		...commonOptions,
		entry: { 'node-extension-host-suite': 'test/integration/node-extension-host-suite.ts' },
		platform: 'node',
		target: 'node22',
		tsconfig: 'tsconfig.node.json',
	},
	{
		...commonOptions,
		entry: { 'web-extension-host-suite': 'test/integration/web-extension-host-suite.ts' },
		platform: 'browser',
		inputOptions: { platform: 'browser' },
		target: 'es2022',
		tsconfig: 'tsconfig.web.json',
		fixedExtension: true,
	},
]);
