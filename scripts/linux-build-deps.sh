#!/bin/sh
# Ubuntu 24.04. Run with sudo after updating the package index.
set -eu
apt-get install -y build-essential pkg-config cmake clang libclang-dev libssl-dev \
  libfontconfig1-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libvulkan-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libx11-xcb-dev libxi-dev libasound2-dev libzstd-dev \
  libsqlite3-dev libx11-dev libxrandr-dev libxinerama-dev libxcursor-dev \
  libxcb-xkb-dev libegl-dev libdbus-1-dev libudev-dev libglib2.0-dev \
  mesa-vulkan-drivers fonts-dejavu-core xdg-utils curl
