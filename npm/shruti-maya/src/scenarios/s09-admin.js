// S9 Host admin API: the real hub with the host's hooks and admin listener. Open, list, pull and
// ack commits, end; grant then revoke a person mid-speech; a wrong admin token and a wrong peer.
// The fault matrix's "consent withdrawn mid-speech" and "host restart" rows too.

import http from "node:http";

const PEOPLE = { "ticket-a": { principal: "desk-1", onBehalfOf: "person-a", tenant: "tenant-1" } };

/** A request from another loopback address (a peer the admin listener does not allow). */
function fromPeer(port, address) {
  return new Promise((resolve) => {
    const request = http.request({ host: "127.0.0.1", port, path: "/v1/admin/dictations", method: "GET", localAddress: address, headers: { authorization: "Bearer maya-admin-token-0123456789" } }, (response) => {
      response.resume();
      resolve({ status: response.statusCode });
    });
    request.on("error", (error) => resolve({ error: error.code ?? String(error) }));
    request.setTimeout(3_000, () => request.destroy(new Error("timeout")));
    request.end();
  });
}

export default {
  id: "S9",
  name: "Host admin API",
  hubs: ["real"],
  skipReason: { fake: "tests the real hub's admin listener and hooks; the fake hub has none" },
  noAccounting: true,
  hubOptions: () => ({ host: { people: PEOPLE }, commitHoldSeconds: 60 }),
  async run(ctx) {
    const hub = ctx.hub;
    hub.token = "ticket-a";
    // A wrong token is refused before anything else: nothing is opened.
    const wrong = await hub.admin("POST", "/v1/admin/dictations", { profile: ctx.profileName, onBehalfOf: "person-a" }, { token: "wrong-token" });
    const listed0 = await hub.admin("GET", "/v1/admin/dictations");
    ctx.expect("a wrong admin token is refused (401) and opens nothing", wrong.status === 401 && listed0.status === 200 && listed0.body.dictations.length === 0, `status ${wrong.status}; ${listed0.body?.dictations?.length} dictation(s) after`);
    const peer = await fromPeer(hub.adminPort, "127.0.0.2");
    if (peer.error === "EADDRNOTAVAIL" || peer.error === "EINVAL") ctx.skip("a wrong peer is refused", `no second loopback address here (${peer.error})`);
    else ctx.expect("a wrong peer is refused before anything is read", peer.status === undefined || peer.status === 403, peer.status ? `status ${peer.status}` : `connection ${peer.error}`);
    // Open, list.
    const opened = await hub.admin("POST", "/v1/admin/dictations", { profile: ctx.profileName, onBehalfOf: "person-a", tenant: "tenant-1", label: "case-889" });
    const id = opened.body?.dictationId;
    ctx.expect("open answers 201 with a dictationId", opened.status === 201 && typeof id === "string", `status ${opened.status} ${JSON.stringify(opened.body)}`);
    const listed = await hub.admin("GET", "/v1/admin/dictations?onBehalfOf=person-a&tenant=tenant-1");
    const entry = listed.body?.dictations?.find((d) => d.dictationId === id);
    ctx.expect("list answers 200 with the dictation as documented", listed.status === 200 && entry?.profile === ctx.profileName && entry?.onBehalfOf === "person-a" && entry?.tenant === "tenant-1" && entry?.label === "case-889", JSON.stringify(entry ?? listed.body));
    const granted = await hub.admin("POST", "/v1/admin/grants", { dictationId: id, person: "person-a", roles: ["speaker", "editor", "viewer"] });
    ctx.expect("a grant answers 204", granted.status === 204, `status ${granted.status} ${JSON.stringify(granted.body)}`);
    // The person speaks through a tab.
    const browser = await ctx.browser();
    const tab = await browser.openTab("A");
    const log = await tab.attach(id, "speaker");
    const sound = ctx.talk(ctx.scale(16_000, 30_000));
    const capture = await tab.speak(log, sound.samples, { speed: 1 });
    await ctx.sleep(ctx.scale(8_000, 15_000));
    // Pull and ack; a pull that is not acked comes again (a host restart loses nothing).
    const pull1 = await hub.admin("GET", "/v1/admin/commits?max=200&waitMs=0");
    const pull2 = await hub.admin("GET", "/v1/admin/commits?max=200&waitMs=0");
    const seqs = (p) => (p.body?.commits ?? []).filter((c) => c.dictationId === id).map((c) => c.seq);
    ctx.expect("pull answers 200; unacked commits come again", pull1.status === 200 && seqs(pull1).length > 0 && seqs(pull2).slice(0, seqs(pull1).length).join() === seqs(pull1).join(), `first ${seqs(pull1).length} commit(s), again ${seqs(pull2).length}`);
    const last = Math.max(0, ...seqs(pull1));
    const acked = await hub.admin("POST", "/v1/admin/commits/ack", { acks: [{ dictationId: id, seq: last }] });
    const pull3 = await hub.admin("GET", "/v1/admin/commits?max=200&waitMs=0");
    ctx.expect("ack answers 204; acked commits never come again", acked.status === 204 && seqs(pull3).every((s) => s > last), `acked to ${last}; next pull ${seqs(pull3).join(",") || "none"}`);
    // Revoke mid-speech: the person's session closes within 1 s with the host's reason.
    const phrasesBefore = ctx.ledger().phrases.filter((p) => p.dictationId === id);
    const revokeAt = Date.now();
    const revoked = await hub.admin("DELETE", "/v1/admin/grants", { dictationId: id, person: "person-a", reason: "consentWithdrawn" });
    const ended = await ctx.waitState(log, "ended", 3_000);
    const state = log.handle.state();
    ctx.expect("a revoke answers 204", revoked.status === 204, `status ${revoked.status} ${JSON.stringify(revoked.body)}`);
    ctx.expect("a revoke closes the session <= 1 s with the host's reason", ended !== null && Date.now() - revokeAt <= 1_000 + 50 && state?.reason === "revoked" && state?.detail === "consentWithdrawn", `${ended ?? "never"} ms; state ${JSON.stringify(state)}`);
    await ctx.until(() => capture.stoppedAt !== null || !capture.live, 1_000, 5);
    ctx.stops.push({ what: "revoke stops the capture", ms: ctx.stopTook(capture, revokeAt) });
    // Parts said before the withdrawal are kept (by saidAtMs): each phrase seen before is committed.
    const all = [];
    for (let i = 0; i < 5; i++) {
      const p = await hub.admin("GET", "/v1/admin/commits?max=500&waitMs=0");
      all.push(...(p.body?.commits ?? []));
      if ((p.body?.commits ?? []).length < 500) break;
    }
    const committed = new Set([...pull1.body.commits, ...all].filter((c) => c.event?.kind === "phrase").map((c) => c.event.phrase.part));
    const missing = phrasesBefore.filter((p) => !committed.has(p.part)).map((p) => p.part);
    const saidBefore = phrasesBefore.filter((p) => p.saidAtMs < revokeAt).length;
    ctx.expect("parts said before the withdrawal are kept", missing.length === 0, `${phrasesBefore.length} phrase(s) before the revoke (${saidBefore} said before it by saidAtMs), ${missing.length} not committed${missing.length ? `: ${missing.join(",")}` : ""}`);
    const endAnswer = await hub.admin("POST", `/v1/admin/dictations/${id}/end`, { reason: "sessionClosed" });
    ctx.expect("end answers 204", endAnswer.status === 204, `status ${endAnswer.status} ${JSON.stringify(endAnswer.body)}`);
    const unknown = await hub.admin("POST", "/v1/admin/dictations/nosuch/end", {});
    ctx.expect("end of an unknown dictation answers 404 with a problem", unknown.status === 404 && typeof unknown.body?.problem === "string", `status ${unknown.status} ${JSON.stringify(unknown.body)}`);
  },
};
