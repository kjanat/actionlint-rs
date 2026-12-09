import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
function run(command, args) {
	const result = spawnSync(command, args, { cwd: root, stdio: 'inherit', shell: false });
	if (result.error) throw result.error;
	if (result.status !== 0) throw new Error(`${command} failed with exit ${result.status}, signal ${result.signal}`);
}

const version = spawnSync('wasm-bindgen', ['--version'], { encoding: 'utf8', shell: false });
if (version.error || version.status !== 0 || version.stdout.trim() !== 'wasm-bindgen 0.2.130') {
	throw new Error('Install the matching CLI: cargo install wasm-bindgen-cli --version 0.2.130');
}
run('cargo', [
	'build',
	'--profile',
	'wasm-release',
	'-p',
	'actionlint-webassembly-bindings',
	'--features',
	'shellcheck',
	'--lib',
	'--target-dir',
	'target',
	'--target',
	'wasm32-unknown-unknown',
]);
run('wasm-bindgen', [
	'target/wasm32-unknown-unknown/wasm-release/actionlint_webassembly_bindings.wasm',
	'--remove-name-section',
	'--remove-producers-section',
	'--target',
	'web',
	'--out-dir',
	'pkg',
	'--out-name',
	'actionlint_rs',
	'--typescript',
]);
