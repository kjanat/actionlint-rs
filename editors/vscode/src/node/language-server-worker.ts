import { parentPort } from 'node:worker_threads';
import { startLanguageServerWorker } from '../shared/language-server-worker-startup.ts';

const port = parentPort;
if (port === null) throw new Error('the language server worker runs only as a worker thread');
startLanguageServerWorker({
	post: message => port.postMessage(message),
	onMessage: listener => port.on('message', listener),
});
