import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { access, cp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { BROWSER_PACKAGE_FILES, PLAYGROUND_MODULES } from './playground-files.mjs';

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
// GitHub Pages serves every file with `Cache-Control: max-age=600`, so a browser can hold an old
// module next to a new page. A directory named after the content gives each build its own addresses.
const sources = [
	...PLAYGROUND_MODULES.map(name => resolve(root, 'examples', name)),
	...BROWSER_PACKAGE_FILES.map(name => resolve(root, 'pkg', name)),
];
const contentHash = createHash('sha256');
for (const source of sources) contentHash.update(await readFile(source));
const modulesAddress = `./modules/${contentHash.digest('hex').slice(0, 16)}`;
const entryAddress = './playground-workbench.mjs';
if (!html.includes(`src="${entryAddress}"`)) throw new Error('Playground entry module is missing');
html = html.replace(`src="${entryAddress}"`, `src="${modulesAddress}/playground-workbench.mjs"`);
const modules = resolve(output, modulesAddress);
await mkdir(resolve(modules, 'pkg'), { recursive: true });
for (const name of BROWSER_PACKAGE_FILES) {
	await cp(resolve(root, 'pkg', name), resolve(modules, 'pkg', name));
}
await writeFile(resolve(output, 'index.html'), html);
for (const name of PLAYGROUND_MODULES) {
	await cp(resolve(root, 'examples', name), resolve(modules, name));
}
await writeFile(resolve(output, '.nojekyll'), '');
console.log(`Pages artifact ready: ${output}`);
