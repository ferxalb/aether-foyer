# Run Foyer on Linux, in the cloud or remotely

Foyer is a native GPUI application, so it needs a display and a Vulkan device. On a cloud
VM or container that has neither, use the software path below. Numbers vary with hardware,
and software rendering is slower than a GPU.

## Requirements

- Linux (x86_64 or aarch64) or macOS 12 or later.
- On Linux: `xvfb`, `mesa-vulkan-drivers` (software Vulkan) and the libraries listed in
  `.github/workflows/linux.yml`. For viewing remotely, add `x11vnc`.

## Headless launcher

```sh
cargo build --release
sh scripts/remote/headless.sh <path-to-built-binary>
```

The launcher starts a virtual display on a free number when `DISPLAY` and `WAYLAND_DISPLAY`
are unset, selects the software Vulkan driver when the machine has no GPU device, runs the
app, and stops everything it started on exit. Set `FOYER_SCREEN=WIDTHxHEIGHTxDEPTH` to size
the display.

## Viewing it remotely

Set `FOYER_VNC=1` to also serve the display over VNC. It listens on loopback only and has
no password, so reach it through an SSH tunnel:

```sh
ssh -L 5900:127.0.0.1:5900 user@host
```

Then connect a VNC client to `127.0.0.1:5900`. Do not expose the port directly.

## Container

```sh
docker build -t foyer .
docker run --rm -it -p 127.0.0.1:5900:5900 -e FOYER_VNC=1 foyer
```

The image runs as an unprivileged user and publishes nothing unless you map the port.

## Linux packaging

`sh scripts/release/package_linux.sh <path-to-built-binary> out` writes a tarball and
SHA-256 file. The release workflow signs and publishes the x86_64 archive separately.
See the [Linux installation guide](installation.md#linux-x86_64). From an extracted package,
run `sh share/headless.sh ./bin/aether-foyer` for a virtual display.
