import { spawnSync } from 'node:child_process';
import { access, cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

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
let html = await readFile(resolve(root, 'examples/playground.html'), 'utf8');
if (!html.includes('<!-- site-navigation -->')) throw new Error('Playground site navigation marker is missing');
html = html.replace(
	'<!-- site-navigation -->',
	'<nav><a href="./api/actionlint/index.html">Rust API documentation</a></nav>',
);

// Only the fixed _site directory immediately inside this repository is removed.
if (dirname(output) !== resolve(root)) throw new Error('Site output must be inside the repository');
await rm(output, { recursive: true, force: true });
await mkdir(output, { recursive: true });
await cp(docs, resolve(output, 'api'), { recursive: true, dereference: true });
await mkdir(resolve(output, 'pkg'));
for (const name of ['actionlint_rs.js', 'actionlint_rs.d.ts', 'actionlint_rs_bg.wasm', 'actionlint_rs_bg.wasm.d.ts']) {
	await cp(resolve(root, 'pkg', name), resolve(output, 'pkg', name));
}
await writeFile(resolve(output, 'index.html'), html);
await cp(resolve(root, 'examples/playground-text-edits.mjs'), resolve(output, 'playground-text-edits.mjs'));
await writeFile(resolve(output, '.nojekyll'), '');
console.log(`Pages artifact ready: ${output}`);
