# Koala

Koala is a native macOS app for chats, code projects and scheduled agents. It uses Rust and GPUI. Connect a model server, select the tools a project can use, and inspect the requests and results for each run.

![Koala chat with a synthetic design project](docs/chat.png)

## Build on macOS

Use macOS 14 or later, Xcode with command line tools, stable Rust with Cargo, Python 3 and Node.js 22 or later. The initial build downloads the locked dependencies.

```sh
npm ci --ignore-scripts
cargo build --locked --release --bin koala
```

To build the signed application, set `KOALA_SIGNING_IDENTITY` to your Apple signing identity and run `npm run pack:mac:local`. Open `dist/Koala.app`. Packaging adds the signed document reader and computer control helpers. The local build does not include notarization.

## First use

1. Open **Settings → Model**. Connect to an Ollama or OpenAI-compatible server and select a model.
2. Create a project in **Chats**. Add only the connections and tools that the project needs.
3. To automate a task, create an agent in **Agents**. Set its instructions, access and schedule in **Agent Settings**. Test it with **Run Now** before you enable its schedule.

A fresh profile contains no agents, accounts or conversations. A model server is required for chats and agent decisions. Koala does not include a model.

## Existing Backbone GPUI users

Quit Backbone GPUI before opening Koala. On first use, choose **Import** to copy the encrypted workspace and keys. The two profiles do not sync. Use Koala for scheduled work after the switch. [Import and recovery guide](docs/migration.md)

## Development

```sh
npm test
node terminal-widths.cjs
cargo test --locked --release --bin koala --features snapshots
```

Snapshot builds use temporary profiles. See [Contributing](CONTRIBUTING.md) for privacy checks and additional test commands.

[Desktop guide](DESKTOP.md) · [Privacy](PRIVACY.md) · [Security](SECURITY.md) · [Changes](CHANGELOG.md) · [License](LICENSE) · [Third-party notices](NOTICE)
