import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';
const [wasmPath, dir, file] = process.argv.slice(2);
const wasi = new WASI({ version: 'preview1', args: ['answers', '/v/' + file], preopens: { '/v': dir } });
const mod = await WebAssembly.compile(await readFile(wasmPath));
const inst = await WebAssembly.instantiate(mod, wasi.getImportObject());
wasi.start(inst);
