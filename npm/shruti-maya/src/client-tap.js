// The repository's own Shruti client (npm/shruti-client), with a tap: every command and sound a
// session sends, with the answer it got, are told to the scope's observer, so Maya can count the parts the
// hub took without a voice (they end quietly, with no event).

import { connect as realConnect } from "../../shruti-client/index.js";
import scope from "./scope.js";

export * from "../../shruti-client/index.js";

export async function connect(options) {
  if (process.env.MAYA_DEBUG === "1") {
    // Every state and message of every session, on stderr (MAYA_DEBUG=1).
    const t0 = Date.now();
    const say = (what) => process.stderr.write(`    [client ${scope.id} ${options.hello.dictationId ?? options.hello.kind} +${Date.now() - t0}ms] ${what}\n`);
    const { onState, onMessage } = options;
    options = {
      ...options,
      onState: (state) => {
        say(`state ${state}`);
        onState?.(state);
      },
      onMessage: (m) => {
        if (m.kind !== "event" && m.kind !== "readiness") say(`message ${JSON.stringify(m).slice(0, 200)}`);
        onMessage?.(m);
      },
    };
  }
  const session = await realConnect(options);
  const send = session.send.bind(session);
  session.send = async (command) => {
    const answer = await send(command);
    scope.observe?.({ kind: "command", dictationId: session.dictationId, command, answer });
    return answer;
  };
  const sound = session.sound.bind(session);
  session.sound = async (frame) => {
    const sentAt = Date.now();
    const answer = await sound(frame);
    scope.observe?.({ kind: "sound", dictationId: session.dictationId, part: frame.part, offset: frame.offset, length: frame.pcm.length, sentAt, answer });
    return answer;
  };
  return session;
}
