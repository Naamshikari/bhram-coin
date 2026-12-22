// The BHRAM Script compiler, away from the page and from the wallet: it sees
// only the text of a program. A program that never ends its own tests can be
// stopped by ending this worker.
export type Job = "check" | "test" | "format";
export interface ProgramAsk { id: number; job: Job | "templates"; source: string }

const ready = (async () => {
  if (__SCRIPT_HASH__ === null) throw new Error("This copy of the site was built without the compiler.");
  const [script, wasm] = await Promise.all([import("#script-js"), import("#script-wasm?url")]);
  const file = await fetch(wasm.default, { integrity: __SCRIPT_HASH__, credentials: "omit" });
  if (!file.ok) throw new Error("The compiler could not be loaded.");
  await script.default({ module_or_path: file });
  return script;
})();
self.addEventListener("message", (e: MessageEvent<ProgramAsk>) => {
  const { id, job, source } = e.data;
  ready.then((s) => self.postMessage({ id, value: JSON.parse(job === "templates" ? s.templates() : s[job](source)) as unknown }))
    .catch((err: unknown) => self.postMessage({ id, error: err instanceof Error ? err.message : String(err) }));
});
