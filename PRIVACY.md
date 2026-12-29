# Privacy

The workspace, recovery files and saved model credentials use AES-256-GCM. Another program running under your account can access your data.

| System | Profile | Key protection |
| --- | --- | --- |
| macOS | `~/Library/Application Support/Koala` | Owner-only files in the adjacent `Koala Keys` directory |
| Linux | `~/.koala` | Owner-only files in `~/.koala/Koala Keys` |
| Windows | `%USERPROFILE%\.koala` | Windows DPAPI protects the workspace key in the profile's `Koala Keys` directory |

Keep keys and backups private. Linux and macOS restrict key folders to mode 0700 and files to 0600. Anyone who obtains the raw key and encrypted files can read the workspace. A copy of a Windows profile alone is insufficient for another Windows account. See [macOS storage and recovery](docs/migration.md).

Ordinary chat copies, project files, downloaded documents, manual lookup shortcuts and exports can contain clear text. Keep them outside repositories and shared folders. Never put credentials in a prompt. The optional terminal runs with your account permissions.

The selected model receives your request, the applicable project or agent context, and relevant tool results. A network model receives this information on another computer, including for scheduled runs. HTTP does not encrypt traffic. Use HTTPS for sensitive work. Koala only sends network API keys over HTTPS. It does not follow model server redirects or use a system proxy for model traffic. Connections can communicate with external services. Research requests can send search terms to providers. Publishing, email delivery and network sharing can disclose selected content. Review permissions, recipients and the run inspector before enabling automation.

New profiles start with network sharing off. Mail, YouTube and publishing credentials last for the session. Quitting clears those session credentials. The app does not need a GitHub account to run.

Use synthetic profiles for development. Never attach a real profile, transcript, token, screenshot of customer data or unredacted inspector export to an issue.
