# Koala

Koala is a native desktop app for macOS, Linux and Windows. It supports chats, code projects and scheduled agents. It uses Rust and GPUI. Connect a model server, select the tools a project can use, and inspect the requests and results for each run.

![Koala chat with a synthetic design project](docs/chat.png)

## Build and run

Install Git, stable Rust with Cargo, Node.js 22 or later with npm, and Python 3.10 or later. Use a native desktop session. The first build downloads the locked dependencies. You do not need an Apple developer account.

- **macOS 14 or later** — Install Xcode and its command line tools. Open Xcode once to finish setup.
- **Windows 11 x64** — Install Visual Studio 2022 Build Tools with Desktop development with C++, the Windows SDK and CMake. Use the stable MSVC Rust toolchain. Add Python to PATH as `python`. Run the commands in a Developer Command Prompt.
- **Ubuntu 24.04 x86-64** — Use X11 or Wayland with a Vulkan driver. After cloning, run `sudo apt-get update` and `sudo sh scripts/linux-build-deps.sh` from the Koala directory.

```sh
git clone https://github.com/cowboyhackr/Koala.git
cd Koala
```

After installing the prerequisites, run these commands on any of the three platforms.

```sh
npm ci --ignore-scripts
cargo run --locked --release --bin koala
```

This opens your normal Koala profile. To test with disposable data instead, append `-- --smoke-test 1180` to the Cargo command. The test saves a sample chat and agent, verifies that the encrypted workspace reopens, displays a window and exits.

## Build a local package

Run `npm run package` on the target system. On Ubuntu x86-64, install `curl` and `desktop-file-utils` first. Run the following from the checkout to fetch and verify the AppImage tools and build without FUSE.

```sh
sh scripts/linux-package-tools.sh
APPIMAGETOOL="$PWD/dist/tools/appimagetool" APPIMAGE_RUNTIME="$PWD/dist/tools/runtime" APPIMAGE_EXTRACT_AND_RUN=1 npm run package
```

| System | Open this local build |
| --- | --- |
| macOS | `dist/local/Koala.app` |
| Windows | `dist\Koala.exe` |
| Linux | `./dist/Koala.AppImage` or `APPIMAGE_EXTRACT_AND_RUN=1 ./dist/Koala.AppImage` without FUSE |

The repository distributes source only. The AppImage uses the host graphics and system libraries. Build on the Linux distribution where you will run it.

On macOS, packaging adds the document reader and computer control helpers. The development bundle uses an automatic ad hoc signature. macOS can request permissions again after a rebuild. For a stable local identity, set `KOALA_SIGNING_IDENTITY` to your Apple development identity and run `npm run pack:mac:local`. This creates `dist/Koala.app`. Both Mac bundles use the same profile. Neither is notarized.

## Platform features

The desktop includes chats, projects, agents, schedules and a terminal. On Windows and Linux, user-selected HTTPS links open in the default browser. For PDF text and OCR, install Poppler and Tesseract on PATH. On Ubuntu use `sudo apt-get install poppler-utils tesseract-ocr`.

Embedded WebKit, browser automation, native dictation, Apple Vision table recognition, computer control, sandboxed project checks and the Backbone import require macOS. Apple Vision table recognition requires both macOS 26 and the macOS 26 SDK or later. Earlier versions use standard OCR. Koala does not run restricted checks without a sandbox.

## First use

1. Open **Settings → Model**. Connect to an Ollama or OpenAI-compatible server and select a model.
2. Create a project in **Chats**. Add only the connections and tools that the project needs.
3. To automate a task, create an agent in **Agents**. Set its instructions, access and schedule in **Agent Settings**. Test it with **Run Now** before you enable its schedule.

A fresh profile contains no agents, accounts or conversations. A model server is required for chats and agent decisions. Koala does not include a model.

## Connect a model server on your network

1. Open **Settings → Network**. Leave **Workspace sharing** off.
2. Under **Remote model server**, enter the **Server URL**. Use the root URL for Ollama, such as `http://192.168.42.7:11434`. For an OpenAI-compatible server, use a URL ending in `/v1`.
3. Click **Connect** or press Enter to get the model list.
4. Select a model under **Available models**. This saves the server and makes the model active for chats and agents.

To switch back, use **Settings → Model → Provider**. To name a server or enter an API key, choose **Add model server…** there.

Koala accepts localhost, private IPv4 addresses and IPv6 unique local addresses. It does not scan your network. Connecting only requests the model list. If the request fails, your active model stays selected.

HTTP sends requests and responses in clear text. Use a trusted network or HTTPS. Network API keys require HTTPS with a trusted certificate for the server IP. If the connection times out, check the server address, listening interface and firewall.

## Existing Backbone GPUI users on macOS

Quit Backbone GPUI before opening Koala. On first use, choose **Import** to copy the encrypted workspace and keys. The two profiles do not sync. Use Koala for scheduled work after the switch. [Import and recovery guide](docs/migration.md)

## Development

```sh
npm test
node terminal-widths.cjs
cargo test --locked --release --bin koala --features snapshots
```

Snapshot builds use temporary profiles. See [Contributing](CONTRIBUTING.md) for privacy checks and additional test commands.

[Desktop guide](DESKTOP.md) · [Privacy](PRIVACY.md) · [Security](SECURITY.md) · [Changes](CHANGELOG.md) · [License](LICENSE) · [Third-party notices](NOTICE)
