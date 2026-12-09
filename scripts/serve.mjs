import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import { PLAYGROUND_MODULES } from './playground-files.mjs';

// Serve only the example and generated WASM assets on loopback.
const files = new Map([
	['/', ['../examples/playground.html', 'text/html; charset=utf-8']],
	...PLAYGROUND_MODULES.map(name => [`/${name}`, [`../examples/${name}`, 'text/javascript; charset=utf-8']]),
	['/pkg/actionlint_rs.js', ['../pkg/actionlint_rs.js', 'text/javascript; charset=utf-8']],
	['/pkg/actionlint_rs_bg.wasm', ['../pkg/actionlint_rs_bg.wasm', 'application/wasm']],
]);
const server = createServer(async (request, response) => {
	const entry = files.get(new URL(request.url, 'http://localhost').pathname);
	if (!entry) {
		response.writeHead(404).end();
		return;
	}
	try {
		const content = await readFile(fileURLToPath(new URL(entry[0], import.meta.url)));
		response.writeHead(200, { 'Content-Type': entry[1], 'Cache-Control': 'no-store' }).end(content);
	} catch {
		response.writeHead(500).end('Build the WASM package first: npm run build:wasm');
	}
});
server.listen(4173, '127.0.0.1', () => console.log('Playground: http://127.0.0.1:4173'));
