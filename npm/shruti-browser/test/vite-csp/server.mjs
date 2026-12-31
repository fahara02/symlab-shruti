// The fixture's web server: the built app under a strict Content-Security-Policy, with the hub
// behind it on the same origin (/v1/ and its WebSocket go through), and every violation report
// the browser sends counted. Node's own modules only.

import { createServer, request as httpRequest } from "node:http";
import { connect } from "node:net";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";

/**
 * The policy under test, one directive per line of the docs (README, "Bundlers and
 * Content-Security-Policy"). `report-uri` only reports; it allows nothing.
 */
export const CSP = [
  "default-src 'self'",
  "script-src 'self'",
  "worker-src 'self'",
  "connect-src 'self' ws: wss:",
  "media-src 'self' blob:",
  "report-uri /csp-report",
].join("; ");

const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".json": "application/json" };

/**
 * Serves `root` at 127.0.0.1 on a free port and passes /v1/ to `hub`. Resolves with its origin,
 * the reports and requests seen so far (`take()` empties them) and `close()`.
 */
export async function serve(root, hub) {
  const target = new URL(hub);
  const reports = [];
  const requests = [];
  const server = createServer(async (req, res) => {
    const path = new URL(req.url, "http://fixture").pathname;
    if (path.startsWith("/v1/")) return passToHub(req, res, target);
    if (path === "/csp-report") return takeReport(req, res, reports);
    requests.push(path);
    if (path === "/favicon.ico") return res.writeHead(204, { "content-security-policy": CSP }).end();
    const file = normalize(join(root, path === "/" ? "index.html" : path));
    if (!file.startsWith(normalize(root))) return res.writeHead(403).end();
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", "content-security-policy": CSP, "x-content-type-options": "nosniff", "cache-control": "no-store" });
      res.end(body);
    } catch {
      res.writeHead(404, { "content-security-policy": CSP }).end();
    }
  });
  server.on("upgrade", (req, socket, head) => {
    const upstream = connect(Number(target.port), target.hostname, () => {
      const lines = [`${req.method} ${req.url} HTTP/1.1`];
      for (let i = 0; i < req.rawHeaders.length; i += 2) lines.push(`${req.rawHeaders[i]}: ${req.rawHeaders[i + 1]}`);
      upstream.write(`${lines.join("\r\n")}\r\n\r\n`);
      upstream.write(head);
      socket.pipe(upstream).pipe(socket);
    });
    upstream.on("error", () => socket.destroy());
    socket.on("error", () => upstream.destroy());
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const origin = `http://127.0.0.1:${server.address().port}`;
  return {
    origin,
    take: () => ({ reports: reports.splice(0), requests: requests.splice(0) }),
    close: () => new Promise((resolve) => {
      server.closeAllConnections();
      server.close(resolve);
    }),
  };
}

/** The hub keeps its own answer; the Host header is kept, so the hub sees the page's origin as its own. */
function passToHub(req, res, target) {
  const upstream = httpRequest({ host: target.hostname, port: target.port, method: req.method, path: req.url, headers: req.headers }, (answer) => {
    res.writeHead(answer.statusCode, answer.headers);
    answer.pipe(res);
  });
  upstream.on("error", () => res.writeHead(502).end());
  req.pipe(upstream);
}

function takeReport(req, res, reports) {
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => {
    try {
      reports.push(JSON.parse(body)["csp-report"] ?? JSON.parse(body));
    } catch {
      reports.push({ unreadable: body });
    }
    res.writeHead(204).end();
  });
}
