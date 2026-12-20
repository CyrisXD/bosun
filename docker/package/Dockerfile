# The tools that build Bosun's Linux packages (AppImage, deb, daemon archive), for either chip.
# Used by scripts/package-linux.sh, so a Mac can build and try them without a Linux machine.
# The release workflow installs the same tools on its runner.
FROM node:24-bookworm
ARG ZIG=0.14.1
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential ca-certificates curl git xz-utils file rsync \
      ruby ruby-dev rpm libarchive-tools squashfs-tools \
      xvfb xauth dbus-x11 bubblewrap procps \
      libnss3 libatk1.0-0 libatk-bridge2.0-0 libcups2 libdrm2 libgtk-3-0 libgbm1 libasound2 \
      libxss1 libxtst6 libsecret-1-0 libnotify4 xdg-utils fonts-liberation \
    && rm -rf /var/lib/apt/lists/* \
    && gem install --no-document fpm
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:/opt/zig:$PATH
RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable \
      --target aarch64-unknown-linux-musl --target x86_64-unknown-linux-musl --component clippy --component rustfmt \
    && mkdir /opt/zig \
    && curl -fsSL "https://ziglang.org/download/${ZIG}/zig-$(uname -m)-linux-${ZIG}.tar.xz" | tar -xJ -C /opt/zig --strip-components=1 \
    && cargo install --locked cargo-zigbuild \
    && npm install -g pnpm@12.26.0 \
    && chmod -R a+rwX /opt/cargo /opt/rustup
# electron-builder's own fpm is built for Intel only.
ENV USE_SYSTEM_FPM=true
WORKDIR /work
