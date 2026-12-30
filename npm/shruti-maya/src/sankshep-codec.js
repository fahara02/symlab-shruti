// The fake codec Maya's Sankshep parts use, the same in the emulated Ison, the fake hub and the
// fake decoder the real hub runs: a packet is "SKF0" then the PCM16LE bytes of up to 320 samples
// (20 ms at 16 kHz), with a pre-skip of 0. It is lossless, so the sample accounting holds exactly.

const MAGIC = [0x53, 0x4b, 0x46, 0x30];
const FRAME = 320;

/** The fake packets of these samples. */
export function encodeFake(pcm) {
  const packets = [];
  for (let at = 0; at < pcm.length; at += FRAME) {
    const frame = pcm.subarray(at, Math.min(pcm.length, at + FRAME));
    const packet = new Uint8Array(4 + frame.length * 2);
    packet.set(MAGIC);
    packet.set(new Uint8Array(frame.buffer, frame.byteOffset, frame.byteLength), 4);
    packets.push(packet.buffer);
  }
  return packets;
}

/** The samples of raw packets from `preSkip` on, `samples` of them; null when they do not hold that many. */
export function decodePackets(packets, preSkip, samples) {
  const chunks = [];
  for (const bytes of packets) {
    if (bytes.length < 4 || MAGIC.some((b, i) => bytes[i] !== b) || (bytes.length - 4) % 2 !== 0) return null;
    chunks.push(bytes.subarray(4));
  }
  const total = chunks.reduce((sum, c) => sum + c.length, 0) / 2;
  if (total < preSkip + samples) return null;
  const all = new Uint8Array(total * 2);
  let at = 0;
  for (const chunk of chunks) {
    all.set(chunk, at);
    at += chunk.length;
  }
  return new Int16Array(all.buffer).slice(preSkip, preSkip + samples);
}

/** The samples of a Sankshep sound command (base64 packets); null when it does not decode. */
export function decodeFake(command) {
  if (!Array.isArray(command.packets) || !Number.isSafeInteger(command.samples) || !Number.isSafeInteger(command.preSkip)) return null;
  const packets = command.packets.map((b64) => new Uint8Array(Buffer.from(String(b64), "base64")));
  return decodePackets(packets, command.preSkip, command.samples);
}
