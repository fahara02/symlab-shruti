"""Dictate to a Symlab Shruti server over WebSocket, from Python.

Needs Python 3.10 or newer and the `websockets` package (pip install websockets); nothing else.

    shruti-server --demo                      # in another terminal
    python dictate.py                         # a hum per part: the demo hears scripted words
    python dictate.py --wav speech.wav        # mono 16-bit 16 kHz sound, one part per 8 s
    python dictate.py --url ws://host:7700 --token "$TOKEN" --profile notes

It opens a dictation as the speaker, sends the sound as binary messages, cuts it into parts,
stops, and prints the phrases and what was placed where. Not certified, not a medical device.
"""

import argparse
import asyncio
import json
import math
import struct
import wave

import websockets

RATE = 16_000
PART_SECONDS = 8


def parts_from_wav(path):
    """The samples of a mono 16-bit 16 kHz WAV file, in parts of at most PART_SECONDS."""
    with wave.open(path, "rb") as sound:
        if (sound.getnchannels(), sound.getsampwidth(), sound.getframerate()) != (1, 2, RATE):
            raise SystemExit("expected mono 16-bit 16 kHz WAV")
        frames = sound.readframes(sound.getnframes())
    samples = struct.unpack(f"<{len(frames) // 2}h", frames)
    step = RATE * PART_SECONDS
    return [list(samples[at:at + step]) for at in range(0, len(samples), step)]


def hum_parts(count):
    """One second of a quiet hum per part."""
    return [[round(3000 * math.sin(index / 9)) for index in range(RATE)] for _ in range(count)]


def sound_message(ask, part, part_start, offset, samples):
    """A binary sound message: ask, part, partStart, offset, then the samples, little-endian."""
    header = struct.pack("<QIQQ", ask, part, part_start, offset)
    return header + struct.pack(f"<{len(samples)}h", *samples)


async def dictate(arguments):
    protocols = ["shruti.v1"] + ([f"bearer.{arguments.token}"] if arguments.token else [])
    parts = parts_from_wav(arguments.wav) if arguments.wav else hum_parts(4)
    async with websockets.connect(f"{arguments.url}/v1/ws", subprotocols=protocols) as socket:
        hello = {"kind": "open", "profile": arguments.profile, "role": "speaker"}
        await socket.send(json.dumps(hello))
        welcome = json.loads(await socket.recv())
        if welcome["kind"] != "welcome":
            raise SystemExit(f"refused: {welcome}")
        print(f"dictation {welcome['dictationId']}")
        ask, part_start = 0, 0
        for part, samples in enumerate(parts):
            ask += 1
            await socket.send(sound_message(ask, part, part_start, 0, samples))
            ask += 1
            cut = {"kind": "cut", "part": part, "partStart": part_start, "length": len(samples)}
            await socket.send(json.dumps({"kind": "command", "ask": ask, "command": cut}))
            part_start += len(samples)
        ask += 1
        stop = {"kind": "stop", "nextPart": len(parts)}
        await socket.send(json.dumps({"kind": "command", "ask": ask, "command": stop}))
        async for text in socket:
            message = json.loads(text)
            if message["kind"] == "event":
                show(message["event"])
                if message["event"]["kind"] == "finished":
                    break
            elif message["kind"] == "closed":
                break


def show(event):
    if event["kind"] == "phrase":
        print(f"  heard: {event['phrase']['text']}")
    elif event["kind"] == "placed":
        for change in event["placement"]["changes"]:
            item = change.get("item")
            if item and item["place"]["kind"] == "field":
                print(f"  {item['place']['field']}: {item['text']}")
    elif event["kind"] == "asked":
        print(f"  question: {event['question']['options']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--url", default="ws://127.0.0.1:7700")
    parser.add_argument("--token")
    parser.add_argument("--profile", default="inspection")
    parser.add_argument("--wav")
    asyncio.run(dictate(parser.parse_args()))


if __name__ == "__main__":
    main()
