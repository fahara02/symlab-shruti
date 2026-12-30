// Ison's sink side (consumeCapture), as its contract stands in @fhr-den/symlab-ison's sink.js:
// the capture's port carries `frame` (pcm, samples, sampleOffset), `end`, `error` and `track`
// events; a sink must take each one synchronously; `end` is answered `drained`. Maya's emulated
// capture is the other end of the port.

export function consumeCapture(port, onEvent) {
  port.onmessage = ({ data }) => {
    try {
      const result = onEvent(data);
      if (result && typeof result.then === "function") throw new Error("Ison sinks must consume frames synchronously");
      if (data?.type === "end") port.postMessage({ type: "drained" });
    } catch (error) {
      port.postMessage({ type: "error", code: "SINK_FAILED", message: String(error?.message ?? error) });
    }
  };
  return () => port.close();
}
