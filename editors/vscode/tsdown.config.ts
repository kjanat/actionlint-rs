import { builtinModules } from 'node:module';
import { defineConfig, type UserConfig } from 'tsdown';

const NODE_BUILT_IN_MODULES = new Set(builtinModules.flatMap(name => [name, `node:${name}`]));

const refuseNodeBuiltInModules = {
	name: 'refuse-node-built-in-modules',
	resolveId(source: string, importer: string | undefined) {
		if (source.startsWith('node:') || NODE_BUILT_IN_MODULES.has(source)) {
			throw new Error(
				`${importer ?? 'an entry'} imports the Node.js module ${source}, which the web extension host lacks`,
			);
		}
		return null;
	},
};

const commonOptions = {
	deps: { neverBundle: ['vscode'], onlyBundle: false },
	sourcemap: false,
	minify: true,
	treeshake: true,
	failOnWarn: true,
	logLevel: 'warn',
} satisfies UserConfig;

export default defineConfig([
	{
		...commonOptions,
		entry: { extension: 'src/node/extension.ts' },
		outDir: 'dist/node',
		format: 'cjs',
		platform: 'node',
		target: 'node22',
		tsconfig: 'tsconfig.node.json',
		copy: [{ from: '../../pkg/actionlint_rs_bg.wasm', to: 'dist' }],
	},
	{
		...commonOptions,
		entry: { 'language-server-worker': 'src/node/language-server-worker.ts' },
		outDir: 'dist/node',
		clean: false,
		format: 'cjs',
		platform: 'node',
		target: 'node22',
		tsconfig: 'tsconfig.node.json',
	},
	{
		...commonOptions,
		entry: { extension: 'src/web/extension.ts' },
		outDir: 'dist/web',
		format: 'cjs',
		platform: 'browser',
		inputOptions: { platform: 'browser' },
		target: 'es2022',
		tsconfig: 'tsconfig.web.json',
		fixedExtension: true,
		define: { 'import.meta.url': 'undefined' },
		plugins: [refuseNodeBuiltInModules],
	},
	{
		...commonOptions,
		entry: { 'language-server-worker': 'src/web/language-server-worker.ts' },
		outDir: 'dist/web',
		clean: false,
		format: 'iife',
		platform: 'browser',
		target: 'es2022',
		tsconfig: 'tsconfig.web.json',
		outputOptions: { entryFileNames: '[name].js' },
		define: { 'import.meta.url': 'undefined' },
		plugins: [refuseNodeBuiltInModules],
	},
]);
