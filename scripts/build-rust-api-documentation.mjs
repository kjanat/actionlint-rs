import { spawnSync } from 'node:child_process';
import { access } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const result = spawnSync('cargo', ['doc', '--workspace', '--no-deps', '--all-features', '--target-dir', 'target'], {
	cwd: root,
	stdio: 'inherit',
	shell: false,
	env: { ...process.env, RUSTDOCFLAGS: process.env.RUSTDOCFLAGS ?? '-D warnings' },
});
if (result.error) throw result.error;
if (result.status !== 0) throw new Error(`cargo failed with exit ${result.status}, signal ${result.signal}`);
await access(resolve(root, 'target/doc/actionlint/index.html'));
