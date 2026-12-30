// MR-hub: the real hub restarts (drained, then started again on its journal files) under a
// dictation the host opened for a person of a tenant, with a label and a grant. After the restart
// the host's view is whole: the admin list shows the profile, person, tenant, label and the acked
// seq; every commit, old and new, names the tenant and the person; the pull goes on after the last
// ack (the unacked ones come again, the acked never); the grant still answers before the
// authorise hook, which now says no for the person.

const PEOPLE = { "ticket-a": { principal: "desk-1", onBehalfOf: "person-a", tenant: "tenant-1" } };

export default {
  id: "MR-hub",
  name: "Hub restart keeps the host's view",
  hubs: ["real"],
  skipReason: { fake: "tests the real hub's admin listener, journal files and hooks across a restart; the fake hub has no admin listener (S16 covers its model of a restart)" },
  hubOptions: () => ({ host: { people: PEOPLE }, commitHoldSeconds: 60 }),
  async run(ctx) {
    const hub = ctx.hub;
    hub.token = "ticket-a";
    const opened = await hub.admin("POST", "/v1/admin/dictations", { profile: ctx.profileName, onBehalfOf: "person-a", tenant: "tenant-1", label: "note-7" });
    const id = opened.body?.dictationId;
    ctx.expect("open answers 201 with a dictationId", opened.status === 201 && typeof id === "string", `status ${opened.status} ${JSON.stringify(opened.body)}`);
    const granted = await hub.admin("POST", "/v1/admin/grants", { dictationId: id, person: "person-a", roles: ["speaker", "editor", "viewer"] });
    ctx.expect("a grant answers 204", granted.status === 204, `status ${granted.status} ${JSON.stringify(granted.body)}`);

    const beforeMs = ctx.rand.int(6_000, 9_000);
    const afterMs = ctx.scale(8_000, 12_000);
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.attach(id, "speaker");
    const sound = ctx.talk(beforeMs + afterMs);
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(beforeMs);

    const ours = (pull) => (pull.body?.commits ?? []).filter((c) => c.dictationId === id && typeof c.seq === "number");
    const named = (commits) => commits.filter((c) => c.tenant !== "tenant-1" || c.onBehalfOf !== "person-a");
    const pull1 = ours(await hub.admin("GET", "/v1/admin/commits?max=500&waitMs=0"));
    ctx.expect("before the restart every commit names the tenant and the person", pull1.length > 1 && named(pull1).length === 0, `${pull1.length} commit(s), ${named(pull1).length} without them`);
    // The host stored every commit it pulled but acked only the first half, then the hub restarts.
    const acked = pull1.length > 1 ? pull1[Math.floor(pull1.length / 2) - 1].seq : 0;
    const ack = await hub.admin("POST", "/v1/admin/commits/ack", { acks: [{ dictationId: id, seq: acked }] });
    ctx.expect("ack answers 204", ack.status === 204, `status ${ack.status}`);
    const trace = pull1[0]?.traceparent ?? null;

    const ended = await hub.drain({ via: "admin" });
    ctx.expect("the drained hub ends with 0", ended.code === 0, `exit ${ended.code} ${ended.signal ?? ""}`);
    // From now on the host's hook says no for the person: only the grant, kept over the restart,
    // lets the speaker back.
    hub.host.denied.add("person-a");
    await hub.restart();
    const restartAt = Date.now();

    const listed = await hub.admin("GET", "/v1/admin/dictations");
    const entry = listed.body?.dictations?.find((d) => d.dictationId === id);
    ctx.expect("after the restart the admin list shows every field it was opened with", entry?.profile === ctx.profileName && entry?.onBehalfOf === "person-a" && entry?.tenant === "tenant-1" && entry?.label === "note-7", JSON.stringify(entry ?? listed.body));
    ctx.expect("after the restart the acked seq is kept", entry?.ackedSeq === acked, `acked ${acked}; listed ${entry?.ackedSeq}`);
    const pull2 = ours(await hub.admin("GET", "/v1/admin/commits?max=500&waitMs=0"));
    const unacked = pull1.filter((c) => c.seq > acked).map((c) => c.seq);
    const again = pull2.map((c) => c.seq);
    ctx.expect("the pull goes on after the last ack: the unacked come again, the acked never", again.every((s) => s > acked) && again.slice(0, unacked.length).join() === unacked.join(), `acked ${acked}; unacked ${unacked.join(",")}; pulled ${again.join(",")}`);
    ctx.expect("after the restart every commit names the tenant and the person", pull2.length > 0 && named(pull2).length === 0, `${pull2.length} commit(s), ${named(pull2).length} without them: ${JSON.stringify(named(pull2)[0] ?? null)}`);

    // The speaker comes back by itself; the grant answers before the hook that says no.
    const resumed = () => ctx.observed.some((o) => o.kind === "sound" && o.sentAt >= restartAt && o.answer?.kind === "taken");
    await ctx.until(resumed, 15_000, 20);
    ctx.expect("the grant is kept over the restart: the speaker is let back", resumed(), `state ${ctx.stateKind(log)}`);
    await ctx.finish(tab, log, capture);
    const pull3 = ours(await hub.admin("GET", "/v1/admin/commits?max=1000&waitMs=0"));
    const newer = pull3.filter((c) => !again.includes(c.seq));
    ctx.expect("commits made after the restart name the tenant and the person", newer.some((c) => c.event?.kind === "phrase") && named(pull3).length === 0 && pull3.every((c) => c.seq > acked), `${newer.length} new commit(s), ${named(pull3).length} without the names`);
    if (trace === null) ctx.skip("the trace is kept over the restart", "the client sent no traceparent");
    else ctx.expect("the trace is kept over the restart", pull3.every((c) => c.traceparent === trace), `before ${trace}; after ${[...new Set(pull3.map((c) => c.traceparent))].join(",")}`);
    hub.host.denied.delete("person-a");
    await ctx.account(20_000);
    await ctx.orphans(browser);
  },
};
