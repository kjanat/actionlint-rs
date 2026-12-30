import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';

function github(...args) {
	return JSON.parse(
		execFileSync('gh', ['api', ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: 'pipe' }),
	);
}

function actionPaths(repository, revision) {
	let response;
	try {
		response = github(`repos/actions/${repository}/git/trees/${encodeURIComponent(revision)}?recursive=1`);
	} catch (error) {
		if (error.stderr?.includes('Git Repository is empty. (HTTP 409)')) return new Set();
		throw error;
	}
	if (response.truncated) throw new Error(`Incomplete tree for actions/${repository}@${revision}`);
	const paths = new Set();
	for (const { type, path } of response.tree) {
		if (/(^|\/)__(?:fixtures?|tests?)__\//.test(path)) continue;
		if (type === 'blob' && /(^|\/)action\.ya?ml$/.test(path)) {
			paths.add(`${repository}/${path}`.replace(/\/action\.ya?ml$/, ''));
		}
	}
	return paths;
}

const repositories = github('orgs/actions/repos?type=public&per_page=100', '--paginate', '--slurp');
const actions = [];
for (const { name, default_branch } of repositories.flat()) {
	const paths = actionPaths(name, default_branch);
	if (!paths.size) continue;
	// A tag on the repository need not contain every action on its default branch.
	const versions = github(`repos/actions/${name}/tags?per_page=100`, '--paginate', '--slurp')
		.flat()
		.filter(tag => /^v(?:0|[1-9]\d*)$/.test(tag.name))
		.sort((a, b) => Number(b.name.slice(1)) - Number(a.name.slice(1)))
		.map(tag => ({ name: tag.name, paths: actionPaths(name, tag.commit.sha) }));
	for (const path of paths) {
		actions.push(
			[path, ...versions.filter(version => version.paths.has(path)).map(version => version.name)].join('\t'),
		);
	}
}

const index = new URL('../crates/actionlint-linter/src/rules/official_actions.txt', import.meta.url);
writeFileSync(index, `${actions.sort().join('\n')}\n`);
