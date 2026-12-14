import assert from 'node:assert/strict';
import test from 'node:test';
import {
	createRemoteDataRetrieval,
	type FetchFunction,
	parsedRetrieveRemoteDataParams,
	UnreadableRemoteDataRequest,
} from '../../src/shared/remote-data-retrieval.ts';

const COMMIT = '11d5960a326750d5838078e36cf38b85af677262';
const commitOfCheckout = { kind: 'commit-of-revision', owner: 'actions', repository: 'checkout', gitRef: 'v4' };
const manifestOfCheckout = {
	kind: 'text-of-file',
	owner: 'actions',
	repository: 'checkout',
	commit: COMMIT,
	path: 'action.yml',
};

test('the requests of the server are read field by field', () => {
	assert.deepStrictEqual(parsedRetrieveRemoteDataParams({ requests: [commitOfCheckout, manifestOfCheckout] }), [
		commitOfCheckout,
		manifestOfCheckout,
	]);
	assert.deepStrictEqual(
		[
			parsedRetrieveRemoteDataParams(undefined),
			parsedRetrieveRemoteDataParams({ requests: [{ ...commitOfCheckout, gitRef: 4 }] }),
			parsedRetrieveRemoteDataParams({ requests: [{ ...manifestOfCheckout, kind: 'tarball' }] }),
		],
		[undefined, undefined, undefined],
	);
});

test('the answer carries what GitHub returned for each request', async () => {
	const asked: string[] = [];
	const fetch: FetchFunction = url => {
		asked.push(url);
		return Promise.resolve(
			url.startsWith('https://api.github.com/')
				? new Response(COMMIT, { status: 200 })
				: new Response('name: Checkout\n', { status: 200, headers: { 'content-type': 'text/plain; charset=utf-8' } }),
		);
	};
	const retrieval = createRemoteDataRetrieval(fetch, () => 0);
	assert.deepStrictEqual(await retrieval.answer({ requests: [commitOfCheckout, manifestOfCheckout] }), {
		retrieved: [
			{ ...commitOfCheckout, retrieved: { kind: 'commit', commit: COMMIT } },
			{ ...manifestOfCheckout, retrieved: { kind: 'text', text: 'name: Checkout\n' } },
		],
	});
	assert.deepStrictEqual(asked, [
		'https://api.github.com/repos/actions/checkout/commits/v4',
		`https://raw.githubusercontent.com/actions/checkout/${COMMIT}/action.yml`,
	]);
});

test('an unreadable request is refused without a fetch', async () => {
	const retrieval = createRemoteDataRetrieval(() => Promise.reject(new Error('fetched')), () => 0);
	await assert.rejects(retrieval.answer({ requests: 'all' }), UnreadableRemoteDataRequest);
});
