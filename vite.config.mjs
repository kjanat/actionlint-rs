import { cp } from 'node:fs/promises';
import { resolve } from 'node:path';
import { defineConfig } from 'vite';

const playground = resolve(import.meta.dirname, 'examples');
const site = resolve(import.meta.dirname, '_site');
const rustApiDocumentation = resolve(import.meta.dirname, 'target/doc');

export default defineConfig({
	root: playground,
	base: './',
	build: {
		outDir: site,
		emptyOutDir: true,
	},
	worker: { format: 'es' },
	plugins: [
		{
			name: 'copy-rust-api-documentation',
			apply: 'build',
			async writeBundle() {
				await cp(rustApiDocumentation, resolve(site, 'api'), { recursive: true, dereference: true });
			},
		},
	],
});
