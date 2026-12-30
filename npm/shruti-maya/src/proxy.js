// A fault-injecting TCP proxy between the client and the real hub (node:net): `cut()` drops every
// connection and refuses new ones until `restore()`; `stall()` stops the bytes both ways while
// the connections stay open; `delay(ms)` holds every chunk that long, in order; `reset()` sends a
// TCP reset on every open connection.

import net from "node:net";

export class FaultProxy {
  constructor(target) {
    this.target = target; // { host, port }
    this.up = true;
    this.stalled = false;
    this.delayMs = 0;
    this.pairs = new Set();
    this.accepted = 0;
    this.server = net.createServer((client) => this.accept(client));
  }

  listen() {
    return new Promise((resolve) => {
      this.server.listen(0, "127.0.0.1", () => {
        this.port = this.server.address().port;
        this.url = `http://127.0.0.1:${this.port}`;
        resolve(this);
      });
    });
  }

  accept(client) {
    if (!this.up) {
      client.destroy();
      return;
    }
    this.accepted += 1;
    const upstream = net.connect(this.target.port, this.target.host);
    const pair = { client, upstream, queues: [[], []], timers: new Set() };
    this.pairs.add(pair);
    const end = () => {
      if (!this.pairs.has(pair)) return;
      this.pairs.delete(pair);
      for (const t of pair.timers) clearTimeout(t);
      client.destroy();
      upstream.destroy();
    };
    client.on("error", end);
    upstream.on("error", end);
    client.on("close", end);
    upstream.on("close", end);
    this.pipe(pair, client, upstream);
    this.pipe(pair, upstream, client);
    if (this.stalled) {
      client.pause();
      upstream.pause();
    }
  }

  pipe(pair, from, to) {
    from.on("data", (chunk) => {
      if (this.delayMs <= 0) {
        if (!to.destroyed) to.write(chunk);
        return;
      }
      const timer = setTimeout(() => {
        pair.timers.delete(timer);
        if (!to.destroyed) to.write(chunk);
      }, this.delayMs);
      pair.timers.add(timer);
    });
  }

  cut() {
    this.up = false;
    for (const pair of [...this.pairs]) {
      pair.client.destroy();
      pair.upstream.destroy();
    }
  }

  restore() {
    this.up = true;
  }

  stall() {
    this.stalled = true;
    for (const { client, upstream } of this.pairs) {
      client.pause();
      upstream.pause();
    }
  }

  unstall() {
    this.stalled = false;
    for (const { client, upstream } of this.pairs) {
      client.resume();
      upstream.resume();
    }
  }

  delay(ms) {
    this.delayMs = ms;
  }

  reset() {
    for (const pair of [...this.pairs]) {
      pair.client.resetAndDestroy?.() ?? pair.client.destroy();
      pair.upstream.destroy();
    }
  }

  close() {
    this.cut();
    return new Promise((resolve) => this.server.close(() => resolve()));
  }
}
