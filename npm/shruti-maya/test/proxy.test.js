import { test } from "node:test";
import assert from "node:assert/strict";
import net from "node:net";
import { FaultProxy } from "../src/proxy.js";

function echoServer() {
  return new Promise((resolve) => {
    const server = net.createServer((s) => s.on("data", (d) => s.write(d)));
    server.listen(0, "127.0.0.1", () => resolve(server));
  });
}

function connect(port) {
  return new Promise((resolve, reject) => {
    const s = net.connect(port, "127.0.0.1");
    const got = [];
    s.on("data", (d) => got.push(d.toString()));
    s.on("connect", () => resolve({ s, got, closed: () => s.destroyed || s.closed }));
    s.on("error", reject);
  });
}

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// covers: REQ-MAYA-003
test("the proxy cuts, refuses, stalls, delays and resets connections", async () => {
  const echo = await echoServer();
  const proxy = await new FaultProxy({ host: "127.0.0.1", port: echo.address().port }).listen();
  try {
    const a = await connect(proxy.port);
    a.s.write("one");
    await wait(100);
    assert.deepEqual(a.got, ["one"]);
    // Delay: the echo comes back no sooner than twice the delay.
    proxy.delay(150);
    const sent = Date.now();
    a.s.write("two");
    while (a.got.length < 2 && Date.now() - sent < 2_000) await wait(10);
    assert.ok(Date.now() - sent >= 280, "held both ways");
    proxy.delay(0);
    // Stall: nothing moves, the connection stays open; unstall lets it through.
    proxy.stall();
    a.s.write("three");
    await wait(200);
    assert.equal(a.got.length, 2);
    assert.equal(a.closed(), false);
    proxy.unstall();
    await wait(200);
    assert.equal(a.got.join(""), "onetwothree");
    // Cut: the connection drops and new ones are refused until restore.
    const closed = new Promise((r) => a.s.on("close", r));
    proxy.cut();
    await closed;
    const refused = await connect(proxy.port).then((b) => new Promise((r) => { b.s.on("close", () => r(true)); setTimeout(() => r(false), 1_000); }), () => true);
    assert.equal(refused, true);
    proxy.restore();
    const c = await connect(proxy.port);
    c.s.write("back");
    await wait(100);
    assert.deepEqual(c.got, ["back"]);
    // Reset: an open connection is reset.
    const reset = new Promise((r) => { c.s.on("error", () => r("error")); c.s.on("close", () => r("close")); });
    proxy.reset();
    assert.ok(["error", "close"].includes(await reset));
  } finally {
    await proxy.close();
    echo.close();
  }
});
