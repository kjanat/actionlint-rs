import init, { LanguageServer } from './pkg/actionlint_rs.js';

const MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS = 200;

const waitingMessages = [];
let server = null;
let queuedAnalysis = 0;

function post(texts) {
	if (texts.length > 0) globalThis.postMessage(texts);
}

function runScheduledAnalysis() {
	post(server.runScheduledAnalysis());
}

function handle(text) {
	post(server.handleMessage(text));
	clearTimeout(queuedAnalysis);
	if (server.hasScheduledAnalysis()) {
		queuedAnalysis = setTimeout(runScheduledAnalysis, MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS);
	}
}

globalThis.addEventListener('message', event => {
	if (server === null) waitingMessages.push(event.data);
	else handle(event.data);
});

await init();
server = new LanguageServer();
for (const text of waitingMessages.splice(0)) handle(text);
