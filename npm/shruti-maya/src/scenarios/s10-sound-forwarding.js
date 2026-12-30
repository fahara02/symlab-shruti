// S10 Sound forwarding: a profile forwards each heard part's sound to the host's sink. The sink
// answers 500 three times for each part, then 204; on a second dictation it answers 410.

import { createHash } from "node:crypto";
import { readdir } from "node:fs/promises";
import path from "node:path";

const PEOPLE = { "ticket-a": { principal: "desk-1", onBehalfOf: "person-a", tenant: "tenant-1" } };
const sha = (bytes) => createHash("sha256").update(bytes).digest("hex");

async function files(dir) {
  const out = [];
  let entries = [];
  try {
    entries = await readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const e of entries) {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) out.push(...(await files(full)));
    else out.push(full);
  }
  return out;
}

export default {
  id: "S10",
  name: "Sound forwarding",
  hubs: ["real"],
  skipReason: { fake: "tests the real hub's forwarding and spool; the fake hub has none" },
  hubOptions: () => ({ host: { people: PEOPLE }, forwardSound: true, commitHoldSeconds: 120 }),
  async run(ctx) {
    const hub = ctx.hub;
    hub.token = "ticket-a";
    const failing = new Map();
    let gone = null;
    hub.host.sinkAnswer = (headers) => {
      const id = headers["shruti-dictation"];
      if (id === gone) return 410;
      const key = `${id}/${headers["shruti-part"]}`;
      const n = failing.get(key) ?? 0;
      failing.set(key, n + 1);
      return n < 3 ? 500 : 204;
    };
    const speakInto = async (label, opened_ = () => {}) => {
      const opened = await hub.admin("POST", "/v1/admin/dictations", { profile: ctx.profileName, onBehalfOf: "person-a", tenant: "tenant-1", label });
      const id = opened.body.dictationId;
      opened_(id);
      const browser = await ctx.browser();
      const tab = await browser.openTab(label);
      const log = await tab.attach(id, "speaker");
      const sound = ctx.talk(ctx.scale(7_000, 12_000));
      const capture = await tab.speak(log, sound.samples, { speed: 1 });
      await ctx.finish(tab, log, capture);
      return { id, browser, tab };
    };
    const one = await speakInto("first");
    await ctx.account(15_000);
    const phrases = ctx.ledger().phrases.filter((p) => p.dictationId === one.id);
    // Each part is posted again after a failure (pauses from 1 s): wait for a 2xx of every part.
    await ctx.until(() => phrases.every((p) => hub.host.sound.some((s) => s.headers["shruti-dictation"] === one.id && Number(s.headers["shruti-part"]) === p.part && s.status === 204)), 40_000, 100);
    const posts = hub.host.sound.filter((s) => s.headers["shruti-dictation"] === one.id);
    const taken = posts.filter((s) => s.status === 204);
    const byPart = new Map();
    for (const s of taken) byPart.set(s.headers["shruti-part"], (byPart.get(s.headers["shruti-part"]) ?? 0) + 1);
    const once = phrases.every((p) => byPart.get(String(p.part)) === 1) && byPart.size === phrases.length;
    ctx.expect("every part arrives once (after three 500s)", phrases.length > 0 && once, `${phrases.length} phrase(s); ${posts.length} post(s), ${taken.length} taken: ${[...byPart].map(([p, n]) => `${p}x${n}`).join(" ")}`);
    const bad = [];
    for (const s of taken) {
      const part = Number(s.headers["shruti-part"]);
      const phrase = phrases.find((p) => p.part === part);
      const samples = sha(s.body.subarray(44));
      if (s.headers["shruti-sha256"] !== sha(s.body)) bad.push(`${part}: Shruti-Sha256 is not the body's`);
      if (s.headers["shruti-sound-sha256"] !== samples) bad.push(`${part}: Shruti-Sound-Sha256 is not the samples'`);
      if (phrase?.soundSha256 !== samples) bad.push(`${part}: the phrase's soundSha256 ${phrase?.soundSha256 ?? "absent"} is not the samples'`);
      if (s.headers["shruti-tenant"] !== "tenant-1" || s.headers["shruti-onbehalfof"] !== "person-a") bad.push(`${part}: tenant/person headers ${s.headers["shruti-tenant"]}/${s.headers["shruti-onbehalfof"]}`);
    }
    ctx.expect("digests match, with tenant and person headers", taken.length > 0 && bad.length === 0, bad.slice(0, 4).join("; ") || `${taken.length} post(s) checked`);
    await ctx.sleep(500);
    const spooled = await files(path.join(hub.dir, "spool"));
    ctx.expect("the spool is empty after", spooled.filter((f) => f.endsWith(".wav")).length === 0, `${spooled.length} file(s) left`);
    await ctx.orphans(one.browser, { label: " (first)" });
    // A sink that answers 410: the sound is released, never posted again.
    const two = await speakInto("second", (id) => {
      gone = id;
    });
    await ctx.account(15_000);
    await ctx.until(() => hub.host.sound.some((s) => s.headers["shruti-dictation"] === two.id), 15_000, 100);
    await ctx.sleep(3_000);
    const posts2 = hub.host.sound.filter((s) => s.headers["shruti-dictation"] === two.id);
    const perPart = new Map();
    for (const s of posts2) perPart.set(s.headers["shruti-part"], (perPart.get(s.headers["shruti-part"]) ?? 0) + 1);
    const spooled2 = (await files(path.join(hub.dir, "spool"))).filter((f) => f.endsWith(".wav"));
    ctx.expect("410 releases the sound", posts2.length > 0 && [...perPart.values()].every((n) => n === 1) && spooled2.length === 0, `${posts2.length} post(s): ${[...perPart].map(([p, n]) => `${p}x${n}`).join(" ")}; ${spooled2.length} spooled`);
    await ctx.orphans(two.browser, { label: " (second)" });
  },
};
