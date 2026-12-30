// S6 No SharedWorker: S2's steps with a dedicated worker per tab (Chrome on Android); the speaker
// and the microphone kept single by Web Locks and the hub.

import { twoTabs } from "./s02-two-tabs.js";

export default {
  id: "S6",
  name: "No SharedWorker",
  async run(ctx) {
    const { browser, a } = await twoTabs(ctx, { sharedWorker: false });
    await ctx.account();
    await ctx.orphans(browser);
    let error = null;
    await a.close().catch((e) => {
      error = e;
    });
    ctx.expect("A closes without an error", error === null, error ? String(error?.stack ?? error).split("\n").slice(0, 2).join(" | ") : "closed");
  },
};
