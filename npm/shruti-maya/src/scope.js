// The globals of one emulated tab or worker, by the scope id in this module's own address.
const id = new URL(import.meta.url).searchParams.get("scope");
const scope = globalThis.__mayaScopes?.get(id);
if (!scope) throw new Error(`maya: no scope ${id}`);
export default scope;
