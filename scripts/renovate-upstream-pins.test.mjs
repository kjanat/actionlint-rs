import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const miseConfiguration = readFileSync(new URL('../mise.toml', import.meta.url), 'utf8');
const renovateConfiguration = JSON.parse(readFileSync(new URL('../renovate.json', import.meta.url), 'utf8'));

test('every Renovate pattern finds exactly one pinned commit in mise.toml', () => {
	assert.ok(renovateConfiguration.customManagers.length > 0);
	for (const manager of renovateConfiguration.customManagers) {
		for (const pattern of manager.matchStrings) {
			const matches = [...miseConfiguration.matchAll(new RegExp(pattern, 'g'))];
			assert.equal(matches.length, 1, manager.depNameTemplate);
			assert.match(matches[0].groups.currentDigest, /^[a-f0-9]{40}$/, manager.depNameTemplate);
		}
	}
});

test('every repository under [bootstrap.repos] has a Renovate pattern', () => {
	const pinnedRepositories = [...miseConfiguration.matchAll(/url\s*=\s*"https:\/\/github\.com\/([^"]+?)\.git"/g)]
		.map((match) => match[1])
		.sort();
	const watchedRepositories = renovateConfiguration.customManagers
		.map((manager) => manager.depNameTemplate)
		.sort();
	assert.deepEqual(watchedRepositories, pinnedRepositories);
});
