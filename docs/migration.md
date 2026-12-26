# Import and recovery on macOS

1. Finish active runs, save any drafts and quit Backbone GPUI. Back up both the workspace and key folders listed below. Keep backups private.
2. Launch Koala and choose **Import**. **Start Empty** creates a separate profile. Quit to defer the decision.
3. Check your projects, chat history, model settings and agent schedules. An overdue agent can run when the workspace opens. Reconnect any session-only services as necessary.

For an offline import without opening the interface or running schedules, use the signed app once.

```sh
dist/Koala.app/Contents/MacOS/koala --import-backbone
```

The importer requires the original encrypted profile and key. It takes the old session lock, copies the profile and credentials into a private staging folder, compares regular file contents, then opens the copied workspace for verification. It preserves the interpreter links in the optional handwriting environment. Other symbolic links stop the import. It refuses to replace an existing destination. If import fails, keep both sets of files and check permissions before trying again.

| Folder under ~/Library/Application Support | Purpose |
| --- | --- |
| Backbone GPUI | Original data |
| Backbone GPUI Keys | Original workspace and model keys |
| Koala | Working copy, including research and chat files |
| Koala Keys | Working copy of the keys |

The profiles diverge after import. While Koala has the imported profile open, it holds the old session lock to prevent simultaneous schedules. Opening Backbone later can still start old schedules. Use only one app for scheduled work.

To roll back, quit Koala, back up both Koala folders, then open the original Backbone GPUI app. The original profile contains data only through the time of import. For disaster recovery, restore a matched pair of data and key folders while both apps are closed. Restore to an empty destination. Keep key folders at mode 0700 and key files at 0600.

The old binary envelope, credential identifiers, archive versions and hidden chat file paths remain compatible by design. The Apple bundle identity is new. macOS can request permission again for microphone, speech or Accessibility features.

## Local lookup sites

To add manual research shortcuts, save a private JSON object as `lookup-sites.json` inside the Koala profile. Restart Koala. Select a site under **Family tree → Sources → Records** and choose **Open source**.

```json
{
  "Sample archive": "https://example.org/archive"
}
```

Use unique names and HTTPS addresses without embedded credentials or custom ports. Invalid entries and names that override built-in sources are ignored. Shortcuts do not grant an agent permission to read a site.
