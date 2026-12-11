import { resolve } from 'node:path';
import { defineConfig } from 'vite';

const playground = resolve(import.meta.dirname, 'examples');

export default defineConfig({
	root: playground,
	base: './',
	build: {
		outDir: resolve(import.meta.dirname, '_site'),
		emptyOutDir: true,
		rolldownOptions: { input: resolve(playground, 'playground.html') },
	},
	worker: { format: 'es' },
});
