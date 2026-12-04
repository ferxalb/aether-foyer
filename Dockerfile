# Cloud/remote runtime for Foyer on Linux: software rendering, virtual display, optional VNC.
# Build:  docker build -t foyer .
# Run:    docker run --rm -it -p 127.0.0.1:5900:5900 -e FOYER_VNC=1 foyer
FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends \
    libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libxcb-xkb-dev \
    libx11-xcb-dev libfontconfig1-dev libvulkan-dev pkg-config cmake \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    xvfb xauth x11vnc mesa-vulkan-drivers libvulkan1 libxkbcommon-x11-0 libwayland-client0 \
    libfontconfig1 fonts-dejavu-core ca-certificates \
    && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home foyer
COPY --from=build /src/target/release/aether-foyer /usr/local/bin/aether-foyer
COPY scripts/remote/headless.sh /usr/local/bin/foyer-headless
USER foyer
EXPOSE 5900
ENTRYPOINT ["sh", "/usr/local/bin/foyer-headless", "/usr/local/bin/aether-foyer"]
