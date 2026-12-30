#!/usr/bin/env node
// A fake Sankshep decoder for the real hub under Maya: it speaks the hub's decoder sidecar
// protocol on stdin and stdout (docs/sankshep.md) and decodes Maya's fake codec. Every message is
// a u32 little-endian body length, then the body. At start: a JSON hello. Request: u32 id, u32
// pre_skip, u32 samples, u32 count, then count times (u16 length, bytes). Reply: u32 id, u8 status
// (0 ok, 1 refused), u32 n, then n samples as i16. It ends when stdin ends.

import { decodePackets } from "./sankshep-codec.js";

const REQUEST_MAX = 4 << 20;

function send(body) {
  const head = Buffer.alloc(4);
  head.writeUInt32LE(body.length, 0);
  process.stdout.write(Buffer.concat([head, body]));
}

function reply(id, pcm) {
  const body = Buffer.alloc(9 + (pcm ? pcm.length * 2 : 0));
  body.writeUInt32LE(id, 0);
  body.writeUInt8(pcm ? 0 : 1, 4);
  body.writeUInt32LE(pcm ? pcm.length : 0, 5);
  if (pcm) Buffer.from(pcm.buffer, pcm.byteOffset, pcm.byteLength).copy(body, 9);
  send(body);
}

function request(body) {
  if (body.length < 16) return;
  const id = body.readUInt32LE(0);
  const preSkip = body.readUInt32LE(4);
  const samples = body.readUInt32LE(8);
  const count = body.readUInt32LE(12);
  const packets = [];
  let at = 16;
  for (let i = 0; i < count; i++) {
    if (at + 2 > body.length) return reply(id, null);
    const length = body.readUInt16LE(at);
    if (at + 2 + length > body.length) return reply(id, null);
    packets.push(new Uint8Array(body.subarray(at + 2, at + 2 + length)));
    at += 2 + length;
  }
  reply(id, decodePackets(packets, preSkip, samples));
}

let buffered = Buffer.alloc(0);
process.stdin.on("data", (chunk) => {
  buffered = Buffer.concat([buffered, chunk]);
  while (buffered.length >= 4) {
    const length = buffered.readUInt32LE(0);
    if (length > REQUEST_MAX) process.exit(2);
    if (buffered.length < 4 + length) break;
    const body = buffered.subarray(4, 4 + length);
    buffered = buffered.subarray(4 + length);
    request(body);
  }
});
process.stdin.on("end", () => process.exit(0));
send(Buffer.from(JSON.stringify({ ready: true, decoder: "maya fake codec" })));
