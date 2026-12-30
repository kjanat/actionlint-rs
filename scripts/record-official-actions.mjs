import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';

function github(...args) {
	try {
		return JSON.parse(
			execFileSync('gh', ['api', ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: 'pipe' }),
		);
	} catch (error) {
		if (error.stderr?.includes('Git Repository is empty. (HTTP 409)')) return { tree: [] };
		throw error;
	}
}

const repositories = github('orgs/actions/repos?type=public&per_page=100', '--paginate', '--slurp');
const actions = new Set();
for (const { name, default_branch } of repositories.flat()) {
	const branch = encodeURIComponent(default_branch);
	const { tree, truncated } = github(`repos/actions/${name}/git/trees/${branch}?recursive=1`);
	if (truncated) throw new Error(`Incomplete tree for actions/${name}`);
	for (const { type, path } of tree) {
		if (/(^|\/)__(?:fixtures?|tests?)__\//.test(path)) continue;
		if (type === 'blob' && /(^|\/)action\.ya?ml$/.test(path)) {
			actions.add(`${name}/${path}`.replace(/\/action\.ya?ml$/, ''));
		}
	}
}

const index = new URL('../crates/actionlint-linter/src/rules/official_actions.txt', import.meta.url);
writeFileSync(index, [...actions].sort().join('\n') + '\n');
