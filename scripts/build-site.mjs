import { spawnSync } from 'node:child_process';
import { access, cp, readFile, rename, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const root = fileURLToPath(new URL('../', import.meta.url));
function run(command, args) {
	const result = spawnSync(command, args, {
		cwd: root,
		stdio: 'inherit',
		shell: false,
		env: { ...process.env, RUSTDOCFLAGS: process.env.RUSTDOCFLAGS ?? '-D warnings' },
	});
	if (result.error) throw result.error;
	if (result.status !== 0) throw new Error(`${command} failed with exit ${result.status}, signal ${result.signal}`);
}

run('cargo', ['doc', '--workspace', '--no-deps', '--all-features', '--target-dir', 'target']);
run(process.execPath, ['scripts/build-wasm.mjs']);

const docs = resolve(root, 'target/doc');
const output = resolve(root, '_site');
await access(resolve(docs, 'actionlint/index.html'));
await build({ configFile: resolve(root, 'vite.config.mjs') });

const page = resolve(output, 'index.html');
await rename(resolve(output, 'playground.html'), page);
const html = await readFile(page, 'utf8');
if (!html.includes('<!-- site-navigation -->')) throw new Error('Playground site navigation marker is missing');
await writeFile(
	page,
	html.replace(
		'<!-- site-navigation -->',
		'<nav><a href="./api/actionlint/index.html">Rust API documentation</a></nav>',
	),
);
await cp(docs, resolve(output, 'api'), { recursive: true, dereference: true });
await writeFile(resolve(output, '.nojekyll'), '');
console.log(`Pages artifact ready: ${output}`);
