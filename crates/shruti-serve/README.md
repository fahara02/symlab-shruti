# shruti-serve

Run Shruti as a server: gRPC, WebSocket, server-sent events and plain HTTP.

All transports over HTTP/1.1 and HTTP/2, plain or TLS, from one listener, held to the same contract tests. The
`shruti-server` binary takes one config file; nobody gets in unless you say so, nothing that was said is logged,
and `/metrics` counts everything except words. Add Shruti's routes to your own axum server, or run the hub in
process.

## Use it

```sh
cargo install shruti-serve
shruti-server --demo
```

## Part of Symlab Shruti

Shruti turns speech into filled-in forms without putting words in anyone's mouth. The whole story, the
guarantees and a demo that runs in your browser: <https://github.com/fahara02/symlab-shruti>.

**Not certified, not a medical device, no claim of compliance with any standard.** Version 0.x: the interface may
still change between minor versions.

MIT licence.
