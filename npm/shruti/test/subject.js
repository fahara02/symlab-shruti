// The package under test: this one, or the one whose index.js the SHRUTI_SUBJECT variable
// names. The native package @fhr-den/symlab-shruti-node runs these same tests through its own
// index.js this way (npm/shruti-node/scripts/test-shared.js), so both packages answer alike.
import { pathToFileURL } from "node:url";

const where = process.env.SHRUTI_SUBJECT;
const subject = await import(where ? pathToFileURL(where).href : "../index.js");

export const { Dictation, checkSettings, BoardView } = subject;
