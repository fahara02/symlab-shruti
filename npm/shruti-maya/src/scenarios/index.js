// The scenarios of docs/maya-scenarios.md, in order, then the fault matrix's own tests.

import s01 from "./s01-single-speaker.js";
import s02 from "./s02-two-tabs.js";
import s03 from "./s03-bfcache.js";
import s04 from "./s04-network-cut.js";
import s04h from "./s04h-hub-down.js";
import s05 from "./s05-rehome.js";
import s06 from "./s06-no-shared-worker.js";
import s07 from "./s07-one-mic.js";
import s08 from "./s08-speaker-crash.js";
import s09 from "./s09-admin.js";
import s10 from "./s10-sound-forwarding.js";
import s11 from "./s11-labels.js";
import s12 from "./s12-second-speak.js";
import s13 from "./s13-silence.js";
import s14 from "./s14-look-back.js";
import s15 from "./s15-key-terms.js";
import s16 from "./s16-drain-restart.js";
import s17 from "./s17-mic-lost.js";
import s18 from "./s18-device-change.js";
import s19 from "./s19-dropped-quanta.js";
import s20 from "./s20-sankshep.js";
import s21 from "./s21-speakers.js";
import { MATRIX_TESTS, MATRIX } from "./matrix.js";
import mrHub from "./mr-hub-restart.js";
import mp from "./mp-first-phrase.js";

export const SCENARIOS = [s01, s02, s03, s04, s04h, s05, s06, s07, s08, s09, s10, s11, s12, s13, s14, s15, s16, s17, s18, s19, s20, s21, ...MATRIX_TESTS, mrHub, mp];

export { MATRIX };
