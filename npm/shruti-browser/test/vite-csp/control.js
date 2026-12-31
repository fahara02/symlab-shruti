// The control: a blob: worker, which `worker-src 'self'` must refuse. Its violation shows that
// the counting (event, report, console) sees one.

export function control() {
  try {
    new Worker(URL.createObjectURL(new Blob(["postMessage(1)"], { type: "text/javascript" })));
    return "made";
  } catch (error) {
    return String(error);
  }
}
