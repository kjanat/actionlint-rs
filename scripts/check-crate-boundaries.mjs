import { spawnSync } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const thisScript = 'scripts/check-crate-boundaries.mjs';
const clippyConfigurationOfPortablePackages = join(root, 'scripts/clippy-for-portable-crates');

/**
 * A `portable` package is one source for `wasm32-unknown-unknown` and the host. A `native`
 * package runs on the host only. A `wasip2-guest` package is a plugin or links into one.
 * The `browser-artefact` package is the cdylib of `pkg/`. A `development` package serves tests
 * and mise tasks.
 */
export const compileTargetClasses = ['portable', 'native', 'wasip2-guest', 'browser-artefact', 'development'];

export const packageDependsOnPackageOfAnotherClass = 'normal dependency on a package of another class';
export const shippedPackageDependsOnDevelopmentPackage =
	'normal dependency of a native or browser-artefact package on a development package';
export const portablePackageHasTargetSpecificDependency = 'target-specific dependency of a portable package';
export const portablePackageHasExternalDependencyOutsideItsAllowList =
	'external dependency of a portable package outside its allow-list';
export const portablePackageAsksForItsTargetOrAFeature = 'portable package asks for its target or for a feature';
export const directoryNamesACrateKeptOutOfIt = 'crate kept out of this directory';

export const standalonePackageHasNoExample = 'example of a standalone package is missing';
export const exampleOfAStandalonePackageRunsInNoTest = 'example of a standalone package without `test = true`';
export const exampleOfAStandalonePackageCanImportAnotherWorkspacePackage =
	'workspace package that only the dev dependencies of a standalone package name';

/**
 * The packages that a program outside this workspace can use alone. An example of each shows that
 * use with the package and its normal dependencies.
 */
export const standalonePackages = [
	'actionlint-actions-expressions',
	'actionlint-glob',
	'actionlint-workflow-documents',
	'actionlint-yaml-syntax',
];

/** The normal dependencies from outside the workspace that each portable package may have. */
export const externalDependenciesAllowedInAPortablePackage = {
	'actionlint': ['actions-rs', 'indoc', 'jsonc-parser', 'serde', 'serde_json', 'toml_edit', 'unicode-width', 'url'],
	'actionlint-rules': ['jiff-tzdb', 'unicode-width'],
	'actionlint-diagnostics': ['serde', 'strsim'],
	'actionlint-lsp': ['indoc', 'lsp-types', 'serde', 'serde_json'],
	'actionlint-analysis': [
		'oxc_allocator',
		'oxc_ast',
		'oxc_ast_visit',
		'oxc_parser',
		'oxc_span',
		'oxc_syntax',
		'proc-macro2',
		'ruff_python_ast',
		'ruff_python_parser',
		'ruff_text_size',
		'shuck-ast',
		'shuck-indexer',
		'shuck-parser',
		'shuck-semantic',
		'syn',
	],
};

const nativeDependencies = {
	'actionlint-project-loading': { feature: 'native', names: ['dirs', 'serde', 'serde_json', 'sha2', 'ureq'] },
	'actionlint-lsp': { feature: 'stdio', names: ['lsp-server'] },
};

/**
 * The crates that no file of a directory names, tests included. The editor features compute with
 * spans and paths. The `protocol` directory of `actionlint-lsp` converts their results to the types
 * of the Language Server Protocol.
 */
export const cratesKeptOutOfADirectory = {
	'crates/actionlint/src/editor_features': ['lsp_types'],
};

const cfgThatNamesATargetOrAFeature =
	/\bcfg(?:_attr|!)?\([^\]]*\b(?:target_os|target_arch|target_family|target_env|unix|windows|feature)\b/;

export function compileTargetOf(workspacePackage) {
	const compileTarget = workspacePackage.metadata?.actionlint?.['compile-target'];
	return compileTargetClasses.includes(compileTarget) ? compileTarget : undefined;
}

export function packagesWithoutACompileTarget(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => compileTargetOf(workspacePackage) === undefined)
		.map((workspacePackage) =>
			`${workspacePackage.name}: [package.metadata.actionlint] compile-target is missing or is none of ${
				compileTargetClasses.join(', ')
			}`
		);
}

/** Cargo compiles a dev dependency for tests only and a build dependency for the host only. */
function normalDependenciesOf(workspacePackage) {
	return workspacePackage.dependencies.filter((dependency) => (dependency.kind ?? null) === null);
}

export function findCompileTargetViolationsInManifests(
	workspacePackages,
	allowedExternalDependencies = externalDependenciesAllowedInAPortablePackage,
) {
	const compileTargetByPackageName = new Map(
		workspacePackages.map((workspacePackage) => [workspacePackage.name, compileTargetOf(workspacePackage)]),
	);
	const violations = [];
	for (const workspacePackage of workspacePackages) {
		const place = workspacePackage.name;
		const compileTarget = compileTargetByPackageName.get(place);
		const allowed = allowedExternalDependencies[place] ?? [];
		for (const { name: subject, optional } of normalDependenciesOf(workspacePackage)) {
			const native = nativeDependencies[place];
			if (
				optional && native?.names.includes(subject)
				&& workspacePackage.features?.[native.feature]?.includes(`dep:${subject}`)
				&& !workspacePackage.features.default?.includes(native.feature)
			) continue;
			const isWorkspacePackage = compileTargetByPackageName.has(subject);
			const dependencyCompileTarget = compileTargetByPackageName.get(subject);
			if (compileTarget === 'portable' && !isWorkspacePackage && !allowed.includes(subject)) {
				violations.push({ rule: portablePackageHasExternalDependencyOutsideItsAllowList, place, subject });
			}
			if (
				['portable', 'wasip2-guest'].includes(compileTarget)
				&& isWorkspacePackage
				&& dependencyCompileTarget !== compileTarget
			) {
				violations.push({ rule: packageDependsOnPackageOfAnotherClass, place, subject });
			}
			if (['native', 'browser-artefact'].includes(compileTarget) && dependencyCompileTarget === 'development') {
				violations.push({ rule: shippedPackageDependsOnDevelopmentPackage, place, subject });
			}
		}
		if (compileTarget !== 'portable') continue;
		for (const dependency of workspacePackage.dependencies) {
			if ((dependency.target ?? null) !== null) {
				violations.push({ rule: portablePackageHasTargetSpecificDependency, place, subject: dependency.name });
			}
		}
	}
	return violations;
}

export function allowListEntriesWithoutADependency(
	workspacePackages,
	allowedExternalDependencies = externalDependenciesAllowedInAPortablePackage,
) {
	const portablePackageByName = new Map(
		workspacePackages
			.filter((workspacePackage) => compileTargetOf(workspacePackage) === 'portable')
			.map((workspacePackage) => [workspacePackage.name, workspacePackage]),
	);
	const problems = [];
	for (const [packageName, allowed] of Object.entries(allowedExternalDependencies)) {
		const portablePackage = portablePackageByName.get(packageName);
		if (portablePackage === undefined) {
			problems.push(
				`${packageName}: the allow-list of external dependencies has an entry for a package outside the portable packages of the workspace`,
			);
			continue;
		}
		const dependencyNames = normalDependenciesOf(portablePackage).map((dependency) => dependency.name);
		for (const dependencyName of allowed) {
			if (dependencyNames.includes(dependencyName)) continue;
			problems.push(
				`${packageName}: the allow-list of external dependencies names ${dependencyName}, a normal dependency that the manifest lacks`,
			);
		}
	}
	return problems;
}

/**
 * Cargo lets an example import the normal and the dev dependencies of its package. The manifest
 * names no target for a dev dependency, so one that only the tests import is reported too.
 */
export function findViolationsOfStandaloneUse(workspacePackages, packageNames = standalonePackages) {
	const packageByName = new Map(
		workspacePackages.map((workspacePackage) => [workspacePackage.name, workspacePackage]),
	);
	return packageNames.flatMap((place) => {
		const workspacePackage = packageByName.get(place);
		const examples = workspacePackage?.targets.filter((target) => target.kind.includes('example')) ?? [];
		if (examples.length === 0) return [{ rule: standalonePackageHasNoExample, place, subject: 'examples/' }];
		const normalDependencies = normalDependenciesOf(workspacePackage).map((dependency) => dependency.name);
		return [
			...examples
				.filter((example) => !example.test)
				.map((example) => ({ rule: exampleOfAStandalonePackageRunsInNoTest, place, subject: example.name })),
			...workspacePackage.dependencies
				.filter((dependency) =>
					dependency.kind === 'dev'
					&& packageByName.has(dependency.name)
					&& !normalDependencies.includes(dependency.name)
				)
				.map((dependency) => ({
					rule: exampleOfAStandalonePackageCanImportAnotherWorkspacePackage,
					place,
					subject: dependency.name,
				})),
		];
	});
}

export function crateNamesThatBuildForWebAssembly(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => compileTargetOf(workspacePackage) === 'portable')
		.map((workspacePackage) => workspacePackage.name)
		.sort();
}

/** Comments, strings and tests count. */
function violationOnEachLineThatMatches(rustFiles, pattern, rule) {
	return rustFiles.flatMap(({ path, text }) =>
		text.split('\n').flatMap((line, index) =>
			pattern.test(line) ? [{ rule, place: path, line: index + 1, subject: line.trim() }] : []
		)
	);
}

/** `rustFiles` holds every file under `src/` of the portable packages. */
export function findQuestionsForATargetOrAFeature(rustFiles) {
	return violationOnEachLineThatMatches(
		rustFiles,
		cfgThatNamesATargetOrAFeature,
		portablePackageAsksForItsTargetOrAFeature,
	).filter(({ place, subject }) => {
		if (place === 'crates/actionlint-project-loading/src/lib.rs') return subject !== '#[cfg(feature = "native")]';
		if (place === 'crates/actionlint-lsp/src/lib.rs') return subject !== '#[cfg(feature = "stdio")]';
		if (place === 'crates/actionlint-project-loading/src/native/atomic_file_write.rs') {
			return subject !== '#[cfg(unix)]';
		}
		return true;
	});
}

/** `rustFiles` holds every file under `src/` of the portable packages. */
export function findCratesNamedInADirectoryTheyAreKeptOutOf(rustFiles, keptOut = cratesKeptOutOfADirectory) {
	return Object.entries(keptOut).flatMap(([directory, crateNames]) =>
		violationOnEachLineThatMatches(
			rustFiles.filter((rustFile) => rustFile.path.startsWith(`${directory}/`)),
			new RegExp(`\\b(?:${crateNames.join('|')})\\b`),
			directoryNamesACrateKeptOutOfIt,
		)
	);
}

export function directoriesWithKeptOutCratesAndNoRustFile(rustFiles, keptOut = cratesKeptOutOfADirectory) {
	return Object.keys(keptOut)
		.filter((directory) => !rustFiles.some((rustFile) => rustFile.path.startsWith(`${directory}/`)))
		.map((directory) =>
			`${directory}: the list of crates kept out of a directory names a directory without Rust files`
		);
}

export function describeViolation(violation) {
	const place = violation.line === undefined ? violation.place : `${violation.place}:${violation.line}`;
	return `${place}: ${violation.rule}: ${violation.subject}`;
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

function readRustFilesOfPortablePackages(workspacePackages) {
	return workspacePackages
		.filter((workspacePackage) => compileTargetOf(workspacePackage) === 'portable')
		.flatMap((workspacePackage) => {
			const directory = join(dirname(workspacePackage.manifest_path), 'src');
			return readdirSync(directory, { recursive: true }).map((file) => join(directory, file));
		})
		.filter((file) => file.endsWith('.rs'))
		.sort()
		.map((file) => ({ path: relative(root, file).split(sep).join('/'), text: readFileSync(file, 'utf8') }));
}

/** Every line that the check prints before it fails. `rustFiles` holds `src/` of the portable packages. */
export function describeEveryViolation(
	workspacePackages,
	rustFiles,
	allowedExternalDependencies = externalDependenciesAllowedInAPortablePackage,
	keptOut = cratesKeptOutOfADirectory,
	packageNames = standalonePackages,
) {
	const violations = [
		...findCompileTargetViolationsInManifests(workspacePackages, allowedExternalDependencies),
		...findQuestionsForATargetOrAFeature(rustFiles),
		...findCratesNamedInADirectoryTheyAreKeptOutOf(rustFiles, keptOut),
		...findViolationsOfStandaloneUse(workspacePackages, packageNames),
	];
	return [
		...packagesWithoutACompileTarget(workspacePackages),
		...violations.map(describeViolation),
		...allowListEntriesWithoutADependency(workspacePackages, allowedExternalDependencies).map((problem) =>
			`${problem}; delete the entry in ${thisScript}`
		),
		...directoriesWithKeptOutCratesAndNoRustFile(rustFiles, keptOut).map((problem) =>
			`${problem}; correct the entry in ${thisScript}`
		),
	];
}

/**
 * The distinct reports in the output of `cargo clippy --message-format json`. Cargo lints the build
 * script of a package with the configuration of its library. A build script runs on the host and may
 * read files, so its warnings are left out.
 */
export function clippyReportsAboutLibraries(cargoOutput) {
	const reports = cargoOutput
		.split('\n')
		.filter((line) => line !== '')
		.map((line) => JSON.parse(line))
		.filter(({ reason, target, message }) =>
			reason === 'compiler-message' && !(target.kind.includes('custom-build') && message.level === 'warning')
		)
		.map(({ message }) => message.rendered);
	return [...new Set(reports)];
}

/**
 * Clippy runs for a target with 32-bit pointers and for the host, where `target_pointer_width` is 64.
 * `--no-deps` leaves out the packages that only a build script uses.
 */
export function main() {
	const workspacePackages = readWorkspacePackages();
	const violations = describeEveryViolation(workspacePackages, readRustFilesOfPortablePackages(workspacePackages));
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
			'--target',
			'host-tuple',
			'--message-format',
			'json',
			...crateNames.flatMap((crateName) => ['-p', crateName]),
			'--lib',
			'--',
			'--no-deps',
		],
		{
			cwd: root,
			encoding: 'utf8',
			env: { ...process.env, CLIPPY_CONF_DIR: clippyConfigurationOfPortablePackages },
			maxBuffer: 64 * 1024 * 1024,
			shell: false,
			stdio: ['inherit', 'pipe', 'inherit'],
		},
	);
	if (result.error) throw result.error;
	const reports = clippyReportsAboutLibraries(result.stdout);
	for (const report of reports) console.error(report);
	return reports.length > 0 ? 1 : result.status ?? 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
	try {
		process.exitCode = main();
	} catch (error) {
		console.error(error.message);
		process.exitCode = 2;
	}
}
