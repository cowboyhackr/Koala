# Privacy

Koala stores its macOS profile in the current user's Application Support folder. See [storage and recovery](docs/migration.md). The workspace, recovery files and model keys use local encryption. Other processes with the same account can access the key files.

Ordinary chat copies, project files, downloaded documents, manual lookup shortcuts and exports can contain clear text. Keep them outside repositories and shared folders. Never put credentials in a prompt. The optional terminal runs with your account permissions.

The selected model receives your request, the applicable project or agent context, and relevant tool results. A remote endpoint sends this information off your Mac. Connections can communicate with external services. Research requests can send search terms to providers. Publishing, email delivery and network sharing can disclose selected content. Review permissions, recipients and the run inspector before enabling automation.

New profiles start with network sharing off. Mail, YouTube and publishing credentials last for the session. Quitting clears those session credentials. The app does not need a GitHub account to run.

Use synthetic profiles for development. Never attach a real profile, transcript, token, screenshot of customer data or unredacted inspector export to an issue.
