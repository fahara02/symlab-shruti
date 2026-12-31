// The real hub: shruti-server (the binary named by SHRUTI_SERVER) started with a config Maya
// writes, its journal in files on disk, hearing through Maya's scripted recogniser over HTTP, and
// reached through the fault proxy. It can be killed (SIGKILL) and started again on the same
// journal, or drained (the admin's call or SIGTERM) and started again. With `host`, Maya also
// plays the host: the identify and authorise hooks, the admin listener's token, and a sound sink
// for forwarded parts. With `speakers`, the hub has `[kantha]` on: the scripted recogniser's
// speaker of each word is read (`answer.word_speaker`), and its Kantha sidecar is one that fails
// at once (its budget long), so nothing may wait for it; a hub built without the cargo feature
// `kantha` refuses that config, and the scenario is skipped.

import { spawn } from "node:child_process";
import { mkdtemp, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import net from "node:net";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { connect } from "../../shruti-client/index.js";
import { FaultProxy } from "./proxy.js";
import { serveScript } from "./recogniser.js";

const ADMIN_TOKEN = "maya-admin-token-0123456789";
const HOOK_TOKEN = "maya-hook-token-0123456789";

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

function reachable(port) {
  return new Promise((resolve) => {
    const socket = net.connect(port, "127.0.0.1");
    socket.on("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.on("error", () => resolve(false));
  });
}

const toml = (value) => JSON.stringify(value);

/** The profile's settings in TOML, from Maya's options. */
function profileToml(name, o) {
  const words = o.words?.length ? `, words = ${toml(o.words)}` : "";
  const recognisers = (o.recognisers ?? ["maya"]).map((r, i) => `{ name = ${toml(r)}${i > 0 ? ", fallback = true" : ""} }`).join(", ");
  let text = `[profiles.${name}.settings]
language = "en"
languages = [{ code = "en", scripts = ["latin"]${words} }]
recognisers = [${recognisers}]
keepsSound = true
liveWords = false
placement = false
${o.hearUnvoiced ? `hearUnvoiced = ${toml(o.hearUnvoiced)}\n` : ""}`;
  if (o.forwardSound) text += `\n[profiles.${name}.forward_sound]\nurl = ${toml(o.forwardSound)}\ntimeout_ms = 2000\n`;
  return text;
}

/** A small host: identify and authorise hooks, a sound sink, all answers scripted by the scenario. */
function startHost(script) {
  const host = { calls: [], sound: [], denied: new Set(), sinkAnswers: [], ...script };
  const server = http.createServer((request, response) => {
    const chunks = [];
    request.on("data", (c) => chunks.push(c));
    request.on("end", () => {
      const body = Buffer.concat(chunks);
      const json = () => {
        try {
          return JSON.parse(body.toString("utf8"));
        } catch {
          return null;
        }
      };
      const reply = (status, value) => {
        response.writeHead(status, { "content-type": "application/json" });
        response.end(value === undefined ? "" : JSON.stringify(value));
      };
      host.calls.push({ at: Date.now(), path: request.url, auth: request.headers.authorization ?? null });
      if (request.url === "/hooks/identify") {
        const { token } = json() ?? {};
        const who = host.people?.[token];
        if (!who) return reply(401, { problem: "unknown" });
        return reply(200, who);
      }
      if (request.url === "/hooks/authorise") {
        const ask = json() ?? {};
        const person = ask.onBehalfOf ?? ask.principal;
        if (host.denied.has(person)) return reply(200, { allow: false, reason: "consentWithdrawn" });
        return reply(200, { allow: true });
      }
      if (request.url === "/hooks/sound") {
        const status = host.sinkAnswer ? host.sinkAnswer(request.headers) : host.sinkAnswers.length > 0 ? host.sinkAnswers.shift() : 204;
        host.sound.push({ at: Date.now(), status, headers: { ...request.headers }, body });
        response.writeHead(status);
        response.end();
        return;
      }
      reply(404, { problem: "no such hook" });
    });
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      host.url = `http://127.0.0.1:${server.address().port}`;
      host.close = () => new Promise((done) => server.close(() => done()));
      resolve(host);
    });
  });
}

/**
 * Starts the real hub for a run. `o`: { expirySeconds, profile, words, recognisers (names),
 * host (hook script: { people: { token: { principal, onBehalfOf, tenant } } }), forwardSound,
 * admin }.
 */
export async function startRealHub(run, o = {}) {
  const binary = process.env.SHRUTI_SERVER;
  if (!binary) throw new Error("SHRUTI_SERVER is not set: the real hub needs the shruti-server binary");
  const dir = await mkdtemp(path.join(tmpdir(), "maya-hub-"));
  const port = await freePort();
  const names = o.recognisers ?? ["maya"];
  const recognisers = [];
  for (const name of names) recognisers.push({ name, served: await serveScript(run.hearing, name) });
  const answer = o.speakers
    ? `answer = { text = "text", words = "words", word_start = "start", word_end = "end", word_speaker = "speaker" }`
    : `answer = { text = "text" }`;
  const host = o.host || o.forwardSound ? await startHost(o.host ?? {}) : null;
  const adminPort = o.admin || host ? await freePort() : null;
  const profile = o.profile ?? "maya";
  let config = `[server]
listen = [{ address = "127.0.0.1:${port}" }]
console = false
shutdown_seconds = 1
idle_seconds = 600
websocket_ping_seconds = 30

[hub]
takeover = "explicit"

[journal]
keep = "files"
folder = ${toml(path.join(dir, "journal"))}
expiry_seconds = ${o.expirySeconds ?? 120}

`;
  if (o.host) {
    config += `[authorise]
mode = "http"
identify_url = "${host.url}/hooks/identify"
authorise_url = "${host.url}/hooks/authorise"
hook_token_env = "SHRUTI_HOOK_TOKEN"
cache_seconds = 0
timeout_ms = 2000

`;
  } else config += `[authorise]\nmode = "allow-local"\n\n`;
  if (adminPort) {
    config += `[admin]
listen = "127.0.0.1:${adminPort}"
allowed_from = ["127.0.0.1"]
token_env = "SHRUTI_ADMIN_TOKEN"
commit_hold_seconds = ${o.commitHoldSeconds ?? 60}
`;
    if (o.forwardSound) config += `sound_spool = ${toml(path.join(dir, "spool"))}\n`;
    config += "\n";
  }
  for (const { name, served } of recognisers) {
    config += `[recognisers.${name}]
kind = "http-json"
url = "${served.url}"
allow_plain_http = true
word_list = { sent = "query", name = "keyterms" }
${answer}

`;
  }
  if (o.speakers) {
    const failing = fileURLToPath(new URL("./kantha-failing-sidecar.js", import.meta.url));
    config += `[kantha]
command = ${toml(process.execPath)}
arguments = [${toml(failing)}]
budget_ms = 30000

`;
  }
  if (o.sankshep) {
    // Sankshep on, decoded by Maya's fake decoder (the fake codec) through the hub's sidecar.
    const decoder = fileURLToPath(new URL("./sankshep-fake-decoder.js", import.meta.url));
    config += `[sankshep]
enabled = true
decoder = ${toml(process.execPath)}
arguments = [${toml(decoder)}]
timeout_ms = 5000

`;
  }
  config += profileToml(profile, { ...o, recognisers: names, forwardSound: o.forwardSound ? `${host.url}/hooks/sound` : null });
  const file = path.join(dir, "shruti.toml");
  await writeFile(file, config);

  const hub = {
    kind: "real",
    dir,
    config,
    port,
    adminPort,
    host,
    recognisers,
    child: null,
    stderr: "",
    token: undefined,
    WebSocket: globalThis.WebSocket,
    exits: [],
  };

  hub.spawn = async () => {
    const child = spawn(binary, ["--config", file], {
      stdio: ["ignore", "ignore", "pipe"],
      env: { ...process.env, SHRUTI_ADMIN_TOKEN: ADMIN_TOKEN, SHRUTI_HOOK_TOKEN: HOOK_TOKEN, RUST_BACKTRACE: "1" },
    });
    hub.child = child;
    child.stderr.on("data", (chunk) => {
      hub.stderr = (hub.stderr + chunk).slice(-20_000);
    });
    // An exit Maya caused is no crash: a kill, or a drain that ended with 0.
    child.on("exit", (code, signal) => hub.exits.push({ at: Date.now(), code, signal, killed: child.mayaKilled === true || (child.mayaDrained === true && code === 0) }));
    for (let i = 0; i < 300; i++) {
      if (child.exitCode !== null) {
        if (hub.stderr.includes("built without the cargo feature `kantha`")) {
          throw Object.assign(new Error("no kantha"), { mayaSkip: "the hub was built without the kantha feature" });
        }
        throw new Error(`shruti-server ended at start (${child.exitCode}): ${hub.stderr.slice(-2000)}`);
      }
      if ((await reachable(port)) && (!adminPort || (await reachable(adminPort)))) return;
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error(`shruti-server did not listen within 30 s: ${hub.stderr.slice(-2000)}`);
  };

  await hub.spawn();
  const proxy = await new FaultProxy({ host: "127.0.0.1", port }).listen();
  hub.net = proxy;
  hub.url = proxy.url;
  hub.directUrl = `http://127.0.0.1:${port}`;

  /** The hub process dies at once (SIGKILL): no goodbye to anyone. */
  hub.kill = async () => {
    const child = hub.child;
    if (!child || child.exitCode !== null) return;
    child.mayaKilled = true;
    const gone = new Promise((r) => child.once("exit", r));
    child.kill("SIGKILL");
    await gone;
  };
  hub.restart = async () => {
    await hub.spawn();
  };

  /**
   * The hub drains before a restart, by the admin's call (`POST /v1/admin/drain`, needs `admin`)
   * or SIGTERM, and ends by itself; resolves with its exit `{ code, signal }`.
   */
  hub.drain = async ({ via = "admin", graceMs } = {}) => {
    const child = hub.child;
    if (!child || child.exitCode !== null) throw new Error("no hub to drain");
    child.mayaDrained = true;
    const ended = new Promise((resolve) => child.once("exit", (code, signal) => resolve({ code, signal })));
    if (via === "sigterm") child.kill("SIGTERM");
    else {
      const asked = await hub.admin("POST", "/v1/admin/drain", graceMs === undefined ? undefined : { graceMs });
      if (asked.status !== 202) throw new Error(`the drain was refused: ${asked.status} ${JSON.stringify(asked.body)}`);
    }
    return ended;
  };

  /** The host makes a dictation in place of one that ended (`onGone`). */
  hub.replacement = async (_oldId, name = profile) => {
    if (adminPort && host) {
      const r = await hub.admin("POST", "/v1/admin/dictations", { profile: name, onBehalfOf: o.replacementFor ?? "person-a" });
      return r.body?.dictationId;
    }
    let made = null;
    const session = await connect({ url: hub.directUrl, transport: "ws", hello: { kind: "open", profile: name, role: "viewer" }, reconnect: false, onMessage: () => {}, onState: () => {} });
    made = session.dictationId;
    await session.close().catch(() => {});
    return made;
  };

  /** A request to the admin listener. */
  hub.admin = async (method, address, body, { token = ADMIN_TOKEN } = {}) => {
    const response = await fetch(`http://127.0.0.1:${adminPort}${address}`, {
      method,
      headers: { authorization: `Bearer ${token}`, ...(body ? { "content-type": "application/json" } : {}) },
      body: body ? JSON.stringify(body) : undefined,
    });
    const text = await response.text();
    let parsed = null;
    try {
      parsed = text ? JSON.parse(text) : null;
    } catch {
      parsed = text;
    }
    return { status: response.status, body: parsed };
  };

  /** Whether the hub process ended on its own (not by a Maya kill): a crash is a red result. */
  hub.crashed = () => hub.exits.filter((e) => !e.killed);

  hub.stop = async () => {
    await proxy.close().catch(() => {});
    await hub.kill().catch(() => {});
    for (const r of recognisers) await r.served.close().catch(() => {});
    await host?.close().catch(() => {});
    await rm(dir, { recursive: true, force: true }).catch(() => {});
  };
  return hub;
}

export const TOKENS = { ADMIN_TOKEN, HOOK_TOKEN };
