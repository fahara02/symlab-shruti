# shruti-server in a container. Build from the repository's root:
#
#   docker build -f crates/shruti-serve/docker/Dockerfile -t shruti-server .
#   docker build -f crates/shruti-serve/docker/Dockerfile --build-arg WORKER_FEATURES=whisper -t shruti-server .
#
# The first builds the server alone (scripted and HTTP recognisers, the rule and AI placers).
# WORKER_FEATURES also builds the native worker with those engines (docs/native.md). The image
# runs as a user without rights, holds no model and no key: mount them (see the compose file).
# /var/lib/shruti and its journal folder belong to that user (mode 0700), so a named volume
# mounted on either starts writable by the server and by no one else.
#
# Base images are pinned by digest; the tag is in the comment beside each.

# rust:1-bookworm
FROM rust:1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS build
WORKDIR /src
# whisper.cpp builds from source when the worker has the `whisper` engine.
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
COPY . .
ARG WORKER_FEATURES=""
RUN cargo build --release --locked -p shruti-serve --bin shruti-server \
 && mkdir -p /out \
 && cp target/release/shruti-server /out/ \
 && if [ -n "$WORKER_FEATURES" ]; then \
      cargo build --release --locked -p shruti-native --bin shruti-native-worker --features "$WORKER_FEATURES" \
      && cp target/release/shruti-native-worker /out/; \
    fi \
 && mkdir -p /state/journal

# gcr.io/distroless/cc-debian12:nonroot (user nonroot is 65532:65532). It carries the CA
# certificates the server checks providers' certificates against (the system's store); a base
# without them (a slim image without `ca-certificates`) fails every provider's TLS handshake,
# shown as why="tls" in the metrics and the log (docs/server.md, "Containers").
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f
COPY --from=build /out/ /usr/local/bin/
COPY --from=build --chown=65532:65532 --chmod=0700 /state /var/lib/shruti
USER nonroot
EXPOSE 7700
HEALTHCHECK NONE
ENTRYPOINT ["/usr/local/bin/shruti-server"]
CMD ["--config", "/etc/shruti/shruti.toml"]
