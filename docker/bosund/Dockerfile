# syntax=docker/dockerfile:1
# The Bosun daemon for a headless Linux host (an M1 running Linux containers, Unraid, a VPS).
# Build from the repo root, for both chip families:
#   docker buildx build --platform linux/amd64,linux/arm64 -f docker/bosund/Dockerfile -t bosun/bosund .
# Run:
#   docker run -d --name bosund -p 7717:7717 -v bosun-data:/data -e BOSUN_HOST_NAME=Unraid bosun/bosund
#   docker exec bosund bosun pair <this machine's Tailscale name>     # prints the link for the app
#   docker exec -it bosund claude                                     # sign Claude Code in, once

FROM rust:1-bookworm AS build
# One build cache per chip family, so a two-platform build does not mix their files.
ARG TARGETARCH
WORKDIR /src
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY crates crates
COPY docker/computer docker/computer
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,id=bosun-target-$TARGETARCH,target=/src/target,sharing=locked \
    cargo build --release --locked -p bosund -p bosun-cli --bin bosund --bin bosun \
    && mkdir /out && cp target/release/bosund target/release/bosun /out/

FROM node:22-bookworm-slim
# Agent CLIs to install with npm. Empty for a daemon with none.
ARG AGENTS="@anthropic-ai/claude-code"
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl git openssh-client tini \
    && rm -rf /var/lib/apt/lists/* \
    && if [ -n "$AGENTS" ]; then npm install -g $AGENTS && npm cache clean --force; fi \
    && useradd --home-dir /data/home --shell /bin/bash bosun \
    && mkdir -p /data/home && chown -R bosun:bosun /data
COPY --from=build /out/bosund /out/bosun /usr/local/bin/
# Everything the daemon keeps (chats, vault, token) and the agents' own sign-ins live in /data.
ENV BOSUN_HOME=/data HOME=/data/home BOSUN_BIND=0.0.0.0 BOSUN_PORT=7717 BOSUN_VAULT_KEY=file
USER bosun
WORKDIR /data
VOLUME /data
EXPOSE 7717
HEALTHCHECK --interval=30s --timeout=3s CMD curl -fsS http://127.0.0.1:7717/health || exit 1
ENTRYPOINT ["tini", "--", "bosund"]
