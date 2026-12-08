import { spawnSync } from 'node:child_process';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const highestLayerThatBuildsForWebAssembly = 2;

export function layerOf(workspacePackage) {
	const layer = workspacePackage.metadata?.actionlint?.layer;
	return Number.isInteger(layer) && layer >= 1 ? layer : undefined;
}

export function findCrateLayerViolations(workspacePackages) {
	const layerByCrateName = new Map(
		workspacePackages.map((workspacePackage) => [workspacePackage.name, layerOf(workspacePackage)]),
	);
	const violations = [];
	for (const workspacePackage of workspacePackages) {
		const layer = layerByCrateName.get(workspacePackage.name);
		if (layer === undefined) {
			violations.push(`${workspacePackage.name}: [package.metadata.actionlint] layer is missing or invalid`);
			continue;
		}
		for (const dependency of workspacePackage.dependencies) {
			if (dependency.kind === 'dev') continue;
			const dependencyLayer = layerByCrateName.get(dependency.name);
			if (dependencyLayer === undefined) continue;
			if (dependencyLayer > layer) {
				violations.push(
					`${workspacePackage.name} (layer ${layer}) depends on ${dependency.name} (layer ${dependencyLayer})`,
				);
			}
		}
	}
	return violations;
}

export function crateNamesThatBuildForWebAssembly(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => layerOf(workspacePackage) <= highestLayerThatBuildsForWebAssembly)
		.map((workspacePackage) => workspacePackage.name)
		.sort();
}

function readWorkspacePackages() {
	const result = spawnSync('cargo', ['metadata', '--format-version', '1', '--no-deps'], {
		cwd: root,
		encoding: 'utf8',
		maxBuffer: 64 * 1024 * 1024,
		shell: false,
	});
	if (result.error) throw result.error;
	if (result.status !== 0) throw new Error(`cargo metadata failed with exit ${result.status}\n${result.stderr}`);
	return JSON.parse(result.stdout).packages;
}

export function main() {
	const workspacePackages = readWorkspacePackages();
	const violations = findCrateLayerViolations(workspacePackages);
	if (violations.length > 0) {
		for (const violation of violations) console.error(violation);
		return 1;
	}
	const crateNames = crateNamesThatBuildForWebAssembly(workspacePackages);
	const result = spawnSync(
		'cargo',
		[
			'clippy',
			'--target',
			'wasm32-unknown-unknown',
			...crateNames.flatMap((crateName) => ['-p', crateName]),
			'--',
			'-D',
			'warnings',
		],
		{ cwd: root, stdio: 'inherit', shell: false },
	);
	if (result.error) throw result.error;
	return result.status ?? 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	try {
		process.exitCode = main();
	} catch (error) {
		console.error(error.message);
		process.exitCode = 2;
	}
}
