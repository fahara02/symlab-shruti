/**
 * Word times from a model's tokens. A transducer gives each token the second it starts at; a word starts at a token
 * that begins with the word mark "▁" (or a space), and ends where the next word starts, or at the end of the clip.
 * The times are given only when the words they make are exactly the words of the text, one per word: otherwise none,
 * and the engine takes the text alone. Nothing here changes a word.
 */

const MARKS = ["▁", " "];
const startsWord = (token) => MARKS.some((mark) => token.startsWith(mark));

/**
 * @param {string} text the heard text
 * @param {string[] | undefined} tokens the model's tokens, in order
 * @param {number[] | undefined} seconds the second each token starts at
 * @param {number} clipMs the length of the clip in milliseconds
 * @returns {{startMs: number, endMs: number}[] | undefined}
 */
export function wordTimes(text, tokens, seconds, clipMs) {
  const words = text.split(/\s+/).filter(Boolean);
  if (!Array.isArray(tokens) || !Array.isArray(seconds) || tokens.length !== seconds.length || words.length === 0) {
    return undefined;
  }
  const starts = [];
  tokens.forEach((token, index) => {
    if (index === 0 || startsWord(String(token))) starts.push(Math.round(Number(seconds[index]) * 1000));
  });
  if (starts.length !== words.length || starts.some((ms) => !Number.isFinite(ms) || ms < 0)) return undefined;
  const times = starts.map((startMs, index) => {
    const next = index + 1 < starts.length ? starts[index + 1] : clipMs;
    return { startMs: Math.min(startMs, clipMs), endMs: Math.min(Math.max(next, startMs), clipMs) };
  });
  for (let index = 1; index < times.length; index++) {
    if (times[index].startMs < times[index - 1].startMs) return undefined;
  }
  return times;
}
