// MP: the host's long poll gets a dictation's first phrase at once. The host keeps one
// `GET /v1/admin/commits?waitMs=20000` outstanding from before the dictation opens, acking what
// each pull gives; the first phrase must come back within 100 ms of its event's `at` (the hub's
// clock, the same machine's), even while the next part is heard.

const PEOPLE = { "ticket-a": { principal: "desk-1", onBehalfOf: "person-a", tenant: "tenant-1" } };
const BUDGET_MS = 100;

export default {
  id: "MP",
  name: "First phrase pulled at once",
  hubs: ["real"],
  skipReason: { fake: "tests the real hub's admin long poll; the fake hub has no admin listener" },
  hubOptions: () => ({ host: { people: PEOPLE }, commitHoldSeconds: 60 }),
  async run(ctx) {
    const hub = ctx.hub;
    hub.token = "ticket-a";
    const seen = [];
    let stop = false;
    // The host's committer: one long poll outstanding at all times, each pull acked.
    const committer = (async () => {
      while (!stop) {
        try {
          const pull = await hub.admin("GET", "/v1/admin/commits?max=200&waitMs=20000");
          const receivedAt = Date.now();
          const commits = (pull.body?.commits ?? []).filter((c) => typeof c.seq === "number");
          for (const c of commits) seen.push({ ...c, receivedAt });
          const acks = Object.entries(Object.groupBy(commits, (c) => c.dictationId)).map(([dictationId, list]) => ({ dictationId, seq: Math.max(...list.map((c) => c.seq)) }));
          if (acks.length > 0) await hub.admin("POST", "/v1/admin/commits/ack", { acks });
        } catch {
          // The hub stopped under the last poll at the run's end.
          return;
        }
      }
    })();
    await ctx.sleep(300);
    const opened = await hub.admin("POST", "/v1/admin/dictations", { profile: ctx.profileName, onBehalfOf: "person-a", tenant: "tenant-1" });
    const id = opened.body?.dictationId;
    ctx.expect("open answers 201 with a dictationId", opened.status === 201 && typeof id === "string", `status ${opened.status}`);
    await hub.admin("POST", "/v1/admin/grants", { dictationId: id, person: "person-a", roles: ["speaker"] });
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.attach(id, "speaker");
    const sound = ctx.talk(ctx.scale(8_000, 12_000));
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    const first = () => seen.find((c) => c.dictationId === id && c.event?.kind === "phrase");
    await ctx.until(() => first() !== undefined, 20_000, 5);
    const phrase = first();
    const late = phrase ? phrase.receivedAt - phrase.event.at : null;
    ctx.expect(`the first phrase is pulled <= ${BUDGET_MS} ms after its event`, late !== null && late <= BUDGET_MS, late === null ? "no phrase pulled" : `${late} ms (seq ${phrase.seq})`);
    const started = seen.find((c) => c.dictationId === id);
    ctx.expect("the open's events woke the waiting poll", started !== undefined && started.receivedAt - started.event.at <= 1_000, started ? `${started.receivedAt - started.event.at} ms` : "none");
    await ctx.finish(tab, log, capture);
    stop = true;
    // The last poll ends with the next news or within its wait; the run does not wait for it.
    void committer;
    await ctx.account(20_000);
    await ctx.orphans(browser);
  },
};
