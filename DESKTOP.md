# Koala desktop

GPUI owns the desktop layout, controls, rendering and events. The macOS build uses system WebKit for the HTTPS browser, saved website content and website layout checks. It runs independently of Electron. The older `gpui-preview` executable continues to run the synthetic benchmark. Its memory and timing results do not apply to the desktop build.

In Agent Settings, use Left and Right on the selected tab to change between Form and YAML. The YAML editor starts at the first line. Press Shift + Tab to return to the tab. In Unread chats, Show more chats moves focus to the first new entry. Mark as read moves focus to the next available entry.

Set the agent context token limit to 128 through 128,000 in Agent Settings, YAML or Contexts. New agents start at 8,000. A saved zero keeps its old meaning until you change the limit. After you save a positive limit, you cannot set it back to zero.

Use Up and Down to change numeric values for model requests, run limits, recovery, tool settings and project checks. Retry delay changes in milliseconds. Undo restores the previous value. For Google Search, select Tool ID to show the Enabled switch.

Undo restores the original text selection. Dictation updates and input method composition each count as one edit. The editor retains up to 40 changes for the focused field and excludes credentials.

Use the arrow keys to open a selection list. Type the first letters of an option or use Home and End to move through the list. Enter or Space applies the choice. Escape cancels it. Tab leaves the list without changing the value.

In Requests and responses, select Stream events on a new streamed model reply. Each page contains up to 64 events. Copy events copies that page as JSON. The saved run keeps parsed provider events, which can contain private text and model reasoning. Long streams use gzip. Each reply can retain up to 16 MiB or 65,536 events. A partial label indicates omitted events. Older replies without saved events keep their original text.

Select a saved error to inspect its JSON. For a saved stream, the dialog can point to the exact output limit or content filter event. It uses the last incomplete frame only if the stream lacks a completion event. A truncated recording uses the saved failure instead. For an imported run, select the error in Requests and responses. Command+F or Control+F selects the search text in this dialog. The run header shows the reason even when the run stopped before its first exchange. The error view retains the original exchange index in a filtered record. It excludes HTTP error bodies and unrelated exchanges. The dialog focuses the saved record and brings the failed value into view. Select All and Copy act on that record. Escape closes the detail. **Copy error** includes the message, reason, recorded time, model, run ID and event locations when available. It can include the failed model reply, which may contain private text. Check the clipboard before sharing. Malformed stream events retain the parse location and preceding model output. Koala discards the malformed data. OpenAI-compatible streaming requires both a completion status and the final [DONE] event. A partial stream cannot dispatch a tool.

For JSON tool decisions, GPUI can remove one to four redundant closing braces after a complete tool object. The recorded response is unchanged. The inspector records the correction. All tool and connection checks still apply.

If a JSON decision has a format error or invalid script input, the same selected model can correct it. A resumable chat allows up to three corrections. An agent uses its saved repair limit. An identical invalid decision stops recovery. Each rejected decision has its own failure record. An invalid request cannot start a tool.

Koala rejects an identical file write or draft commit after a saved result in this run or a matching retry history. Unsaved proposals and failed actions do not count as completed writes.

With repair attempts available, a failed Project Files write can prompt the selected model to inspect the same target once. It can request a read, a search or a directory listing within the original connection and draft. The run remains unsuccessful. A second write requires a new request.

## Run and verify

On macOS, GPUI reads its workspace key and encrypted local model keys from `~/Library/Application Support/Koala Keys`. The folder requires mode 0700 and each file requires mode 0600. GPUI rejects symbolic links, hard-linked files, other owners and broader permissions. Access by other programs running under your account is possible. Keep this folder private and outside shared projects. Store a protected backup separately from the workspace. An encrypted profile cannot open without its original `workspace.key`. When upgrading an older encrypted profile, transfer its original 32-byte workspace key once before opening it. Reconnect the local model if its separate credential has not been transferred. GPUI never falls back to the system password store.

Mail, YouTube and publishing credentials last only until GPUI quits. The connection names and settings remain. After a restart, open the mailbox to sign in. For YouTube or Cloudflare Pages, select Test to open the connection editor and supply the key. Unattended operations that need a missing credential stop without contacting that provider.

If startup fails, use Retry or press Enter to reopen the same GPUI profile. Only one retry can run at a time. A locked or invalid workspace stays closed. This action does not replace damaged files or reset settings.

On macOS the initial frame is 1180 × 800 points and the minimum frame is 360 × 540. AppKit supplies the title bar height. Closing the window leaves Koala in the Dock. Close Window and Quit ask before interrupting work, discarding a message typed before chat creation, or closing a project, agent or tool editor. Keep open cancels that request. Save failures and unsaved source files still block closing. Closing releases the window, stops its network service and requests cancellation of pending work. Closing Reflection returns to the previous area. Select the Dock icon to reopen. Quit exits the application. Windows and Linux exit when the last window closes.

Use a recent stable Rust toolchain and Node for the shared build assets. Install the locked root packages with `npm ci` for all native editor colors. From the repository root, run the following commands.

```sh
cargo run --locked --release --manifest-path Cargo.toml --bin koala
cargo test --locked --release --manifest-path Cargo.toml --bin koala --features snapshots
```

For local macOS signing, set `KOALA_SIGNING_IDENTITY` to your Apple development identity. Run `bash pack-desktop.sh`. The app is in `dist/Koala.app`. The macOS bundle ID is `io.github.koala.desktop`.

Select **Settings → Model** and connect a local or private network server. Use the server root for Ollama or the `/v1` endpoint for OpenAI-compatible models. Test Model Connection checks the selected model in the list and requests a short streamed reply. It sends only the diagnostic prompt, with a 16-token output limit and a 90-second deadline. Discovery never generates text. A change to the provider, model, address, key or context length clears the test result. Connect saves the server and selection. GPUI encrypts each model key in a separate file bound to its exact endpoint and connection revision. The app refuses redirects. For named endpoints select Model server in the connection editor. Each saved connection has a separate credential revision. Select it under Provider. A changed endpoint or key requires reconnection.

On macOS, the new profile is in `~/Library/Application Support/Koala`. The initial profile is empty. On first launch, choose Import to copy an existing Backbone GPUI profile, or Start Empty for a separate workspace. On all three platforms the desktop protects the main workspace and new recovery files with AES-256-GCM and a private 32-byte key file. On first open it validates the previous JSON file, checks the encrypted copy against the original bytes, then replaces the file atomically. The filename remains `workspace.json`. Older versions cannot read the encrypted file. See [Privacy](PRIVACY.md) for Windows and Linux profile locations and key protection. Separate ordinary chat copies, generated files and research exports remain unencrypted. Do not put secrets in prompts or local tool results. A profile lock prevents concurrent writers. A damaged profile is left intact.

Schedules start paused until the next local midnight for a new profile. The scheduler saves one deadline per enabled agent. After a restart or wake, an overdue schedule starts once when capacity is available. Daily times follow the host calendar. Hourly and minute intervals measure elapsed time from save or the last normal start. Retries and context updates leave the deadline intact. On upgrade, an agent without a stored deadline gets a future deadline. Times inside a pause are skipped. Pause for today suspends automatic starts. Manual Run remains a separate action. Pause holds the run at a request, stream, retry or tool boundary. The in-flight operation may finish. Resume releases it. A model call can remain blocked until the next network read or timeout after Stop. A missed schedule is not replayed. The snapshot build uses a fresh temporary profile, disables scheduling and uses no saved keys.

Model statistics refresh every five seconds while the Model view is open. Ollama reports active context and memory. The last response speed uses measured output tokens and generation duration for the selected server and model. The session cache retains no prompts or answers. When timing is unavailable, GPUI shows No measurement.

### Check saved connections

Run the Koala executable with the following options. The examples use the signed Mac package.

From the repository root, run the signed app with this option.

```sh
"dist/Koala.app/Contents/MacOS/koala" --check-connections
```

To check only mailbox folder access, use `--check-mailboxes`. This option skips model and publishing connections. Both checks reject missing projects and duplicate mailbox IDs. For IMAP, a failed TCP connection can try another address for the same provider within a ten-second budget. A failed TLS check or login ends the attempt.

The command opens the existing encrypted GPUI profile for reading. It does not open a window, start the scheduler or create a profile. It checks the model list, mail folder lists, a public YouTube channel and Cloudflare Pages project metadata for configured connections. It prints only provider names and status. A successful result does not verify sending mail, publishing or running an agent. Exit status 1 indicates a failed check. Status 2 indicates a profile or invocation error.

### Dynamic pages

Local Preview, Workspace and Browser Checks can follow links and JavaScript navigation between HTML files in the same supplied bundle. Include each target in the supporting files. No other file or host becomes available. A multi-page preview keeps the entry file name. A return link can use that name, including the .htm or .html extension. Older bundles without an entry name use index.html with leading underscores if needed to avoid a duplicate. The preview keeps its own session values across navigation.

Browser Checks waits up to five seconds for a missing control. The check continues in the next document after a click. Both sizes run independently with temporary storage.

For a live site that requires JavaScript, open the requested page in Workspace. Review the rendered page. Under Share links, select any public links that the model can follow. The list offers up to 30 visible links from the same origin and excludes query strings, fragments and recognized sensitive paths. No link is selected by default. A model can request a selected link by its number. Koala opens it through the public reader without the manual browser session. Sharing a page gives no control over the live tab.

### Desktop controls

In the agent editor, action buttons wrap individually. A narrow window on a Mac shows project tool actions on hover or keyboard focus. Touch and screen reader users retain the actions. On macOS the dialog background uses the last GPUI frame from the same view and project. Changing the view or window size releases the blurred image. If the image is unavailable, GPUI uses the normal background tint alone.

The terminal supports DEC line drawing, UK and US character sets, shift controls, cursor save and restore, alternate screen switching and repeated characters. A single repeat is limited to the number of cells on the screen. The terminal tracks tab stops in each screen, supports insert and new line modes, and honors changes to automatic wrapping at the right margin. Soft reset clears insert mode and restores automatic wrapping. It keeps the text, tab stops and new line setting. Extended RGB colors accept an omitted color space. Underline variants use the native single underline.

The manual browser accepts Back and Forward gestures. A change to the address, including a fragment change, invalidates pending review. Reload a page if its WebKit process stops. Research Browser can follow named anchors and identify search controls from visible labels in the same document. By default, automated inspection leaves scripts off.

For an authorized public page, the model can include `"javascript":true` in an open action. This requests fresh HTML. WebKit checks the static document first, then runs inline JavaScript in a temporary sandboxed frame. A fill, click or scroll replays the earlier interactions against the same source. Scrolling runs page handlers for content that appears later. The browser checks control identities and rejects changed or ambiguous targets. A new page starts with scripts off. The session accepts up to 32 interactions per page, subject to the worker timeout. It does not share a login, cookies or storage with Workspace. The WebKit process has no network access. Relative requests and public HTTPS script addresses declared in the original HTML can appear in `resources`. Page code cannot add third-party addresses. External script responses must be JavaScript. JSON stays on the page origin. For each necessary public resource, the model must choose `{"action":"load","url":"…"}` with the exact listed address. Koala checks the source grant, origin, request path and block list. It issues one public HTTPS GET with no cookies, credentials, redirects or page headers. It accepts UTF-8 JavaScript and valid JSON. The limit is 1 MB per response, 2 MB total and 16 resources per page. The model sees the resulting controls, page text and a receipt. Replaying the page uses only those responses, including the exact query strings. Opening another page clears the resources. Use Workspace for other cross-site requests, authentication, form submission and sites that require a persistent browser.

The optional `browser::resources::public_https_script_and_json` test uses the public jsDelivr and JSONPlaceholder services. Run it separately from offline verification with the snapshot executable in `BB_TEST_MEASURE_EXE`. It loads a versioned JavaScript file and package metadata into a test document. A second page loads that library from another origin before it fetches a synthetic task from a public API. It has no account or model access.

## Evaluation history

History counts a new, cited Research Plan assertion once per key. A new relationship can add two people to the graph. A person or relationship added by the model remains provisional until confirmed. Coding results count successful checks when checks are available. Missing token or price data does not imply zero cost. Previously saved completion scores stay unchanged.

## Project delivery

For new project deliveries, the local chat shows the goal threshold and assessment from the initial run. They stay with the original run. They are excluded from the delivered messages, browser sharing, project chat files and follow-up requests. The local view hides the assessment if the source is archived, the destination changes, the delivered answer changes or the chat moves.

## Model tests

Costs loads the rates for the model in the selected run. Type a model name or choose a suggestion. Save rates updates the local cost estimates for that model. It does not change the active model or send a request.

Evals starts with reference cases for the selected agent type. A saved dataset belongs to one agent. Run saved cases uses the selected model server and up to four distinct models. It sends the test prompt without project messages or tools. Test answers must match after Unicode normalization and whitespace cleanup. The comparison is case sensitive.

The last ten new comparisons per agent include the prompts, expected answers, model answers, elapsed time and failures. Regression counts compare the same model, endpoint and dataset revision. Older GPUI comparisons remain separate. Changing the dataset during a test prevents a stale result from being attached to the new dataset.

## Tool timeouts

Edit a built-in tool in Tools or from a project. Choose 1 to 300 seconds. Page App Builder also supports up to 1,800 seconds or no tool limit. A run limit still applies. Google retains its own timing controls. The next request takes a snapshot of the limits of its authorized tools.

A tool shares its time across source downloads and checks. A background Project Check uses the shorter of the saved tool and command limits. Existing commands keep their own timeout until a tool timeout is saved. A longer tool timeout cannot extend a service limit. Local operations check time at safe stopping points. A blocking OS call can return later. A timeout cannot undo a completed computer action.

## Run progress

The run view shows the current tool while it works. Saved shows the time of the last successful checkpoint in this run. Search and crawler results show counts from the recorded tool response. Select the inspector for the full request and result. Live status does not count as a tool result.

## Agent context access

Contexts → New creates a named collection of JSON records. Select Shared or a single agent as owner. Ownership restricts eligible agents. Save access separately. Existing text contexts retain their original editing and proposal behavior. With a collection, each record has a unique lowercase ID. Edit an existing ID to replace it, or use a new ID to add a separate record. Records and History check the current revision before saving. Removing a collection revokes its grants. Restoring it from Review leaves grants off. A backup includes private records and history in plain JSON. Import assigns new context IDs, preserves owner restrictions and grants no access.

Open Agent Settings → Contexts to start on Access for the saved agent. Records, Review, History, Runs, New and Back up use the same manager as Agents → Contexts. Save access writes the selected agent's permissions immediately. The open form or YAML receives the access settings for that agent only. Other edits remain in the draft. Close without saving to discard changes to permissions.

Open Agents → Contexts → Access. Select the agent and its records, select rights, then choose Save access. Preview saved context shows the JSON for the initial saved task. Each record includes its context name. Legacy text stays intact as one record. Equal scores use the saved access order. A relationship requires both people in the same request. Context Record includes the current version and allowed actions for each writable context. Review grants include up to ten pending proposals per context. The limit includes this data and the JSON structure. If the permissions alone exceed the limit, increase it before starting a run. Contexts → Runs shows the selected records and retrieval time for new requests. The agent editor and YAML use the same settings. New agents start with a token limit of 8000. History contains Import for private GPUI context backups.

For a page builder, select a Research agent in Private family preview. Select Update Workspace when the tree grows to enable updates for that source. Changing the source clears this choice. Off removes the private output grant and cancels queued updates. The builder must have only Page App Builder. Leave other connections and delivery empty. Read-only access to a linked pair of family contexts is optional. The preview data stays local. Preview saved context shows the local tree for a private builder. Other agents see the record blocks used by the model.

People and relationships are shared contexts. Each relationship context points to one people context. Grant read access to both. A research agent with Propose can submit records for human review. Review groups draft records by agent when the saved evidence includes quotations from at least two sites. Select the sources to use and identify an original record. Submit for approval creates a pending proposal. Relationship drafts require the reviewed IDs and names of both people. Under Records, select saved research or enter the record and citations. Supply two exact quotations from different source sites. Mark the original record. Review checks the saved document versions, permissions and identities again. The reviewer checks source independence, facts and conflicts. GPUI blocks direct changes and historical restores for family records. Remove dependent relationships before deleting a person. Context backups include the quotations and review decisions. Import checks the approval records without retrieving the source pages. Import only trusted backups.

Structured keeps record order. Exact ranks records by matching words. Semantic uses local word co-occurrence within the authorized records. Hybrid combines both scores and keeps unmatched records last. A follow-up includes the question in the search. Token limit uses UTF-8 bytes as a conservative upper bound, capped at half the model context length. Zero preserves the previous unlimited behavior. Collections contribute individual records that fit. A relationship requires both people in the same request. Runs shows the selected IDs, available count and delivery size.

Run on context change is optional. Changes to readable records queue one run per agent and wait during a schedule pause. The queue survives restart and rechecks grants. A writer or reviewer cannot trigger itself. An edit made by a context-triggered run cannot start another context-triggered run.

## Save recovery

To convert an encrypted recovery file to a separate encrypted workspace, run the signed GPUI executable with `--recover-workspace SOURCE NEW_FILE` on the original Mac. Use the recovery file as SOURCE. The destination must be new. This command does not open the app, run schedules or replace the active workspace.

If a local save fails, Retry save writes the latest workspace. Scheduled starts and remote editing wait for recovery. Copy unsaved changes puts a JSON Patch on the clipboard. The patch may include private messages. Use saved version requires confirmation and a readable saved workspace. It keeps a private recovery file in the GPUI profile before replacing the session. Restoring keeps the longer schedule pause and turns off network access.

## Navigation

Keyboard focus follows the selected chat, run or project into view. Show more moves focus to the first newly visible row. A manual scroll keeps its position until focus changes.

Drag a project or chat above or below a row. Drop a chat on a project heading to put it at the end. Press Escape to cancel a drag. With a row focused, use Command + Option + Up or Down on macOS, or Control + Alt + Up or Down on other platforms, to move it one position. Chats and Code have separate project order.

GPUI also keeps a private, unencrypted copy of each saved chat, including archived chats, under `code/<chat-id>/.backbone/chat.json` in its own profile. The workspace is authoritative. Changes to these copies do not import a chat. A background writer combines pending saves and removes only the matching chat file after deletion. Agent runs and Reflection are excluded. The file list and built-in folder tools exclude .backbone. Programs and shells you start as your user can still read your local files.

## Chat history

Manage chats and Manage runs apply to the selected owner. Archiving the open chat selects the first remaining chat in that project and restores its draft. Archiving the open run returns to its agent. Save or discard open file edits first. A failed save keeps the selection available for retry.

Use Chat history → Import chat history to select a Koala workspace JSON file. Include any separate tool archives referenced by the chats in the same selection. The importer validates project and chat IDs, original archive bindings, history boundaries and record counts. It rejects collisions without replacing existing projects. Review the list before you select Import. Copied projects retain their IDs, order, section references, context and memory. For incomplete project lists the importer uses the saved section order for the remaining projects. Projects with the same name show the section in parentheses when necessary. Selectors that include both Chats and Code also distinguish matching names across those areas. The import creates no credentials, tool grants, jobs or schedules. Legacy shared memory stays inactive. Historical events remain available for inspection. GPUI uses message, request and tool completion times for imported chat dates. Old report titles can supply a display date if no timestamp is available. These reports remain ordinary chats.

Moving a chat to another project keeps prior messages visible. Only messages after the move enter the next request or authorize a URL. When an older GPUI chat contains requests from a different or unknown project, earlier messages remain visible but inactive until a new conversation turn. The next request uses only new messages.

## Native view coverage

Package startup checks cover macOS, Linux and Windows. The full snapshot suite runs on macOS. Each test view uses temporary data.

| Area | Implemented | Open items |
| --- | --- | --- |
| Chats and projects | Drafts, project order, drag and drop, history, search, archive, context and memory, chat-specific options, bulk archive and restore, next and historical request previews, two streaming model protocols, retry, native Markdown tables, inline styles, code copying, HTTPS link review, native text composition, unread chats, access to used tools and connections, saved file changes and macOS dictation | Remaining keyboard and accessibility cases |
| Agents | Form and YAML, schedule, limits, completion checks, retry policy, authorized upstream outputs, saved contexts, revision checks, proposal approval, historical grants, follow-ups, scorecards, run history and trends, cost rates, human and model ratings, versioned reference cases and exact answer tests, local project delivery, saved per-agent mail checkpoints, manual pause and resume, follow-up retry instructions, native or JSON tool decisions, searchable run records and raw events, goal assessment, context delivery and citation metrics | Additional delivery destinations |
| Research | Read Sources, Research Plan with scoped records, exact citations and conflicting claims, Hyper Web Crawler with same-site queues, cached sources, notes, literal passages and paged search, searchable versioned documents, exact quotes, saved findings, provisional people and relationships, confirmation, private GEDCOM imports and exports, manual leads, navigable tree, branch queue, research settings and private preview grants, review of supporting or contradictory citations and local TrOCR alternatives | Automatic reconciliation of conflicting records |
| Settings | Appearance, name, logo, server, model choice and pull, model parameters and statistics, first-decision model, concurrency, model server benchmark, Reflection and LAN sharing, scoped remote editing and network preference restoration | Full remote desktop services |
| Connections | Named local model APIs, local folders with readable, writable and immutable paths, Cloudflare Pages, read-only YouTube metadata and title scans, inbox access through Gmail and Zoho OAuth or IMAP, mailbox selection, adding a message to project context, session credentials, separately authorized Zoho reply review and delivery receipts | Live provider verification |
| Tools | Shared permission checks and model actions, custom executables, Python, Fab Lab, standalone program generation, tool groups, local documents, Google, configurable search engines, DuckDuckGo, Brave, Open Archives, Wikidata, Chronicling America and 1950 Census result parsing, PDF and image reading through PDFKit and Vision, table extraction and public HTTPS source reader, isolated research browser, calculator, isolated Email Processor model calls, isolated local report staging, diffs, revision and commit checks, public post review and manual Cloudflare Pages deployment, Computer Use and demo | Scripted interaction with dynamic pages |
| Code | File path entry, native picker, opening in VS Code on macOS, terminal file execution, creation, editing, draft review for new and existing files, chat-specific file selection and terminal sessions, syntax colors, project checks, permission and conflict checks, numbered inline change review with context and end-of-file changes and a resizable terminal with colors and scrollback | Terminal compatibility outside the supported VT sequences |
| Workspace | Agent overview beside Workspace with a page picker scoped to the selected agent, private interactive pages, HTML editor, updates by owner and title, desktop and mobile checks, scripted local browser checks, Cloudflare Pages deployment, local HTML previews, source agent triggers, manual HTTPS navigation, device previews, layout reports, Markdown run summaries | Interaction with live sites that require JavaScript and additional hosting providers |

Computer Use requires macOS Accessibility access, a tool grant, a model action and consent for each operation. A control action requires the most recent inspection of the same application. Dictation requires microphone and on-device speech permissions. Mail credentials last for the current session. Test builds disable these services. The visual checks use synthetic fixtures. Live accounts, microphone capture and accessibility actions require separate acceptance tests.

A generated page stays linked to its chat or agent run. On a new result, the current conversation can open its preview automatically. A background update leaves the active conversation in place. Closing Workspace suppresses automatic opening in that chat until the user reopens it or restarts the app. Moving the chat clears the link. While the app is open, switching chats or returning from Code restores the last selected preview, saved website or source position for that chat and project. A new source or page can replace this selection. Closing a source or website can reveal a remaining local preview without visiting another site.

Opening an HTTPS address manually uses a nonpersistent browser in Workspace. The model has no access to its cookies or input. Saved HTML runs in a separate sandboxed document with network requests blocked. Select Fit, Desktop or Mobile for the layout, then Browser checks for a report.

The website checker renders at 1440 × 900 and 390 × 844 in isolated transient views. It checks document overflow, clipping, small text, some contrast combinations, images and controls. It returns measurements and issues to the model. A rejected page does not replace a saved page. These checks do not evaluate every visual or interaction problem.

Local Preview and Browser Checks can reopen a generated HTML page by its artifact ID in the same chat. They also accept the exact path of a saved Code Tool HTML file in that chat if it still matches the Workspace revision. Edited files require a current folder grant.

A connected page can load explicitly listed HTML templates from its local asset set. The page cannot navigate to a template or request files outside that set.

Browser Checks accepts an optional list of 1–100 interaction steps on an authorized HTML file. With that tool granted, Page App Builder and Code Tool can include steps on HTML drafts, including a new standalone HTML program or complete embedded document. The generator keeps the same tests during repair. A request with browser tests must produce HTML. Steps can fill and click controls, transfer in-memory test files, draw on a canvas, reload, test an attached download link and restore it to a file input. Include an explicit assertion or a canvas change check. Each width starts fresh and runs the same tests. Assertions wait up to five seconds for a change within the overall preview timeout. Each report lists actions, start and finish times, errors and the number of skipped steps. Reload preserves the test history. The summary uses the first failing step from either width. A draft revision repeats the original tests. A separate check failure requires a pass on the same file with the same test plan.

On macOS a saved Workspace app can keep localStorage in the encrypted workspace. The page ID, owner, source and assets must match. Changing the code or supporting files starts an empty storage area. Deleting the page removes the saved values. Session storage lasts only for the current frame. Both areas share a limit of one million UTF-16 code units. Model requests, shared pages and browser checks do not receive these values. A recovery copy of the workspace can contain private values. The test worker can read local blob and data downloads. It has no network access. These checks use synthetic pointer events and cannot reproduce every operating system interaction.

New scripts use an ID based on the saved name. Duplicate names receive a numeric suffix. Renaming a tool preserves the ID. Deleted tools, existing grants and recorded calls reserve their IDs. Previously saved IDs still work. On macOS, Stop and time limits terminate the custom tool's process group. The output limit is 64 KiB across standard output and standard error.

Only grant custom programs you trust. Programs run as your OS user. A fixed executable receives model input on standard input. A custom program can read files or use the network independently of the built-in tools.

Use **Koala → Settings → Reflection** to select a Koala checkout. Select the path in the header to show the source directory. Close Reflection cancels its pending request and returns to the earlier conversation. Reflection limits its temporary grant to existing Rust files and Rust module directories under `src/desktop`. Its model can propose review drafts. Reflection history is kept in the private profile. The file grant is excluded from the profile.

In **Settings → Network**, enter the model server URL and click **Connect** to list models. Select a model to activate it and save the server under **Model → Provider**. The query does not share the workspace or change the active model.

Workspace sharing starts off. Enabling it creates a session certificate and password and binds to a private network interface. The next launch restores the switch with fresh credentials and an empty selection. A failed startup leaves sharing off and retains the saved preference. Use Retry or Keep off after restart in Network settings. GPUI uses an available port to avoid a collision with another desktop app. Verify the SHA-256 fingerprint before entering the password. Select chats or pages for reading. A second permission exposes the draft or page source and allows edits to it and the title. A browser edit to one field can merge with a desktop change to the other field. Conflicting edits to the same field, revoked access and open local dialogs block the save. The browser keeps unsaved edits in session storage for that tab. Retry save resubmits the edited fields. Use saved version retains one previous draft for review in the same tab. If storage is unavailable, keep the tab open and use Copy unsaved changes. Closing the tab can discard these drafts. These local copies may include private data. Editing a draft does not send a message. For an editable chat, Send messages with project context and memory is a separate permission. It starts off for each session. A permitted Send uses the selected model, the project’s current context and memory, and the active chat history. Replies can reveal this information to everyone with the session credentials. Shared messages have no tools or connector grants. The desktop rejects stale or replayed submissions. Retry save only saves a draft. Removing edit or read access also removes Send access. Agent runs, tool records and Reflection remain private. Tests use synthetic requests and no LAN listener.

Choose saved model servers under Provider. Model server edits the direct URL only. If switching back to Custom server fails, correct that URL and select Connect. The active provider stays selected until the connection succeeds. Add model is available on idle Ollama servers.

Use View → Clear Terminal Output after a program exits. The shortcut is Command + Shift + K on macOS or Control + Shift + K on Linux and Windows. It cannot stop a live shell or program. The terminal keeps 2,000 lines of scrollback per session. Drag to select text. Double-click a word, file path or URL. Triple-click a logical line, including its wrapped rows. Continue dragging to select whole words or lines. Hold Option on macOS or Alt on other systems as you start dragging to select a rectangle. Each selected row becomes a separate line when copied. Scrolling keeps the selection. Shift-click to extend it to another row or page. Select All includes the current terminal’s scrollback. New output and resizing clear the selection. On macOS use Command + C to copy and Command + V to paste. Control + C interrupts the running program. Shift + Page Up or Page Down scrolls by one screen. The terminal accepts multiline pastes only when the active program enables bracketed paste.

File actions require a manual choice and a saved file in the current chat or a connected folder with terminal permission. The app passes the path as an argument to the interpreter. Only start a terminal for a trusted folder. It runs with the signed-in user's OS permissions. The model cannot type in it or read its output. A folder grant is separate from terminal access. Readable paths restrict file tools to the listed paths and their descendants. A dot grants the full tree. Leave writable paths empty for read-only access. Immutable paths permit new files and block edits to existing files. Existing folder grants retain their previous access until edited. Path restrictions apply to file operations. A separately enabled terminal, repository checkout or custom executable has OS permissions.

Hyper Web Crawler can start with authorized HTTPS links or resume a saved queue. It keeps up to 5,000 pending pages in each research scope. It checks site rules on every page and redirect. Links and redirects must stay on the starting origin. HTML metadata, plain text, JSON, RSS, Atom and sitemaps use the response content type. Plain text and API values cannot schedule more requests. The index keeps up to 200,000 characters per page. Research database groups versions by page and text. Tracking parameters and fragments do not create independent sources. Each citation keeps its original location and version. It skips blocked pages. Both crawlers restore access denials for the original project or agent, including equivalent Reddit post URLs. A later verification screen cannot replace an earlier readable version. Both crawlers keep site delays across calls. HTTP 429 or 503 stops the batch and sets a one-minute minimum wait for that site. Hyper Web Crawler keeps unprocessed jobs and a timed-out job in the queue. A failed check requires an explicit refresh. Queue status shows attempts and pending, failed, blocked and completed jobs. Saved document versions, passage offsets and notes belong to a project or agent. The inspector keeps the page content while the model receives short excerpts and can request more. Hyper Web Crawler searches the current version of each page using SQLite FTS5 in memory. Results rank title matches more highly and mark matching text in brackets. Use quotes for a phrase, an asterisk for a prefix or parentheses to group AND, OR and NOT. After a syntax error the tool can quote punctuation and report the effective query. If plain words give no matches on the first page, the tool can return up to three related passages separately. Reads return up to 12,000 Unicode characters per page. An explicit read or passage request can still use an older version ID. The GPUI crawler does not follow redirects.

For Site Publishing, connect a project folder and a Cloudflare Pages destination. Grant both and the Site Publishing tool. The model may prepare a selected public-post JSON export and read its status. In a Cloudflare Pages connection, select Review public posts. On macOS, select Preview public copy to see the selected HTML and media in an isolated view. Back returns to review. No upload starts in the preview. Use Publish selected posts to start a deployment. Check deployment checks the existing deployment. Open published site is available after verification of the deployed files. Review media carefully, including any identifying metadata. The app uploads the selected public copy to the configured branch only after you choose Publish selected posts. Any content change requires a new handoff. The app reports a verified URL only after checking the live files. Tokens stay in memory for the current session. Automated tests use an in-memory service and make no public deployment.

Local project delivery is optional. A successful initial run adds one unread chat containing the final answer to the selected project. The agent retains its own instructions and permissions. For mail runs the destination must own all selected accounts. A follow-up does not create another delivery.

To create a local report draft, connect a repository root, enable file edits and local release drafts, set an absolute validation executable, and specify two relative paths such as `reports/{date}.md` and `reports/{date}.json`. Grant Repository Release separately. The tool copies committed files into a private repository under the profile’s `drafts` directory. It checks the report, generates its manifest, runs the configured check, and commits those two files and any registered HTML pages if they pass. The check runs in the restricted macOS process described below. Use a trusted program. Draft repositories have no remote. The tool does not publish them. A draft can be created in one call or started, staged, inspected with status and diff, and committed. Use revise on a validated draft to make a new copy based on that commit. A change to the original repository HEAD, owner or connection settings invalidates reuse.

Fab Lab creates a disabled Python tool from the description, using the selected model. Review the source in Tools. Enabling it grants local execution when separately selected for a project or agent. Generated Python tools have a JSON text, integer or no-input contract. Code Tool accepts a connected file change or standalone instructions in 20 command-line languages and HTML. For a command-line program the selected model gets a separate request for prerequisites, build commands and a run example. GPUI displays the instructions in program review. It does not execute the instructions. A failed instruction request leaves the source available. Program review also offers Save as and Copy source. The app keeps generated source in a private per-chat folder. Open in Code reads that copy. A later generation creates a new folder. GPUI creates a separate disabled tool for a generated command-line program. Review the source and enable the tool in Tools, then grant it to a project or agent. The Python 3 adapter passes the argument array directly to the required runtime or compiler. The runtime must be installed. Edits to the chat copy leave the tool unchanged. Edits to the tool files apply to future calls. HTML documents do not create executable tools. HTML and complete embedded HTML templates undergo desktop and mobile checks without running the generator output as a program. The checks cannot verify markup assembled dynamically at runtime.

The chat sidebar links to tool and connection settings. Select an approved change to see the time and changed lines. The local history keeps up to 160 changed lines and 24 KB per approval. It stays out of model requests. Revealing a path in Finder requires the current tool and folder permissions.

Code keeps up to ten open files per chat in memory. Switching chats leaves the terminal running. Use Stop to end it. Returning to the same chat reloads the selected file from disk. Double-click the Workspace or terminal divider to reset it, or drag it. Click a divider to use the arrow keys, Home or End. The profile stores the split settings.

Context Record submits proposed appends and replacements to Contexts → Review. A manual approval checks the saved grant and revision before it updates a record. The previous version stays in History. Older requests may only have a context name. New requests record context IDs and revisions. A selected record permits reading and proposing by default. Clear Propose for read-only use. Additional rights can allow direct appends, edits, clearing, renaming and review of another agent’s proposals. These permissions apply to text records. Family confirmation stays separate. Restore opens a prior revision for review. Import adds GPUI backup records with fresh IDs and no grants.

Process new messages only applies to initial runs. Each account starts with the preceding 24 hours. Search Mail uses server receipt times, includes the start and excludes the end. The next period starts at the previous completed search's run start time. A different account, folder or query starts a fresh period. A retry reuses a recorded period with matching settings. The search follows server pages, including empty pages, and records the counts. At 384 KiB of headers or 512 pages GPUI returns a continuation offset. An incomplete search or an unread result leaves the period open. Search Mail returns matching messages from the selected folder and omits completed IDs. Read Mail must use an ID from that search. Checkpoints advance only after a successful final answer and any required local delivery. They are local to the agent and account and include the folder and IMAP UID validity. The app does not change server read flags. A follow-up can revisit older messages.

Retry for a new-mail run requires a complete saved search for each selected mailbox. The model must request a new search. Koala limits the results to the original account, query, period and message IDs, including messages already processed in that run. A missing message or changed IMAP mailbox generation stops that search. A retry can produce a new report. It cannot send automatic replies, create delivery chats or change the next mail period.

The run list and Markdown summary show a count for a completed new-mail check. Each message counts once per account. A missing page, an unchecked account or an unread match leaves the count unknown. A successful check with no matches shows zero. The model still receives the search result and produces the answer.

For a new-mail report, the model can give Read Mail a list of 1 to 25 message IDs from one authorized search account. A grouped read uses the saved agent instructions. It splits returned bodies at 3,000 UTF-16 units without splitting characters. Each isolated request sends at most five parts to the selected model. The report lists the number of empty or truncated bodies. The run inspector keeps the original reads and each model exchange. A group shares the Read Mail timeout and accepts up to 2 MiB of returned records. Failed groups leave their checkpoints open. Automatic replies, local chat delivery and follow-ups still use individual reads.

YouTube requires a key for each app session. Grant the YouTube API connection and tool separately. It supports channel lookup, upload listings, video metadata and paged scans for literal title terms over inclusive UTC days. It does not download transcripts. For upload lists, the model receives identical channel and broadcast fields once per page in `videoDefaults`. The run inspector retains the original response. Video detail requests retain descriptions.

Connectors lists accounts for the selected project. To change an address, add a separate connection. For IMAP, expand **Connection settings** to change a password. Select **Test connection** in a saved mailbox to check the provider’s folder list. It runs in the background. A success requires a response from the selected provider. The test does not open messages, save folder names or send mail. Changing the form, account or project discards the result. Use Talk2Machine for the Zoho Mail API, Zoho Mail for IMAP, or Gmail for Google OAuth or IMAP. The refresh control checks the local credential binding and the connected file or folder. In Agent Settings, File paths lists the path and its access level. Select each path separately. Opening the list grants no access. Opening an agent editor starts this local status check in the background. Status checks wait up to 10 seconds. The agent editor waits up to 30 seconds for folders. IMAP lists up to 500 selectable folders. The Zoho IMAP selector includes both IMAP host names for each of the eight regions accepted by Koala. Search Mail uses Gmail search syntax when the server advertises the Gmail extension. Other IMAP servers search headers and message text. This can return more results for a saved search that previously matched only the subject. Use the exact subject filter supported by your provider when necessary. Type a server name or select a suggestion. A change to the server name clears the app password field. Each IMAP page contains up to ten messages. The next page starts below the last UID and requires the same account, folder, query and mailbox generation. Read Mail requires the message ID returned by the current IMAP search. A numeric UID alone is insufficient. For saved new-mail retries, GPUI matches older UIDs after a new search and keeps the original checkpoint. Folder labels show decoded Unicode names. Saved selections and message checkpoints keep the server path. Retry starts a new check without changing the saved selection. Late results cannot replace the current draft. With multiple accounts selected, Load folders lists shared folder IDs and names. Inbox uses the standard INBOX identifier. A saved selection remains available even if the list does not include it. These waits do not cancel a pending save or message delivery. Open the mailbox to check server access. An older Talk2Machine connection that used the wrong OAuth provider requires a new sign-in. The app will not send those credentials to Zoho.

Gmail API search uses ten results per page. Continuations stay in memory and are bound to the current account, search, folder and time window. Gmail and IMAP use plain text for the body and skip attachments. A message with only HTML cannot be added to project context. The reader limits text to 100,000 UTF-16 code units. IMAP checks the 2 MiB message limit before downloading its body. Adding mail to project context requires the resulting context to fit the Koala limit of 16,000 UTF-16 code units. Existing context stays intact.

Zoho OAuth inboxes have a separate Reply authorization control. A second grant for the same account enables plain-text replies to messages with the subject Chat. Draft reply sends the message body to the selected local model without project history, memory, attachments, tools or credentials. The request and response are visible while the message is open. Review the text and the recipient. Use Send reply to initiate manual delivery. GPUI rechecks the original message and writes a private claim before the POST. Denied or unconfirmed receipts block repeats. Check Zoho Sent for unconfirmed delivery. Removing authorization deletes the local reply token. It does not revoke access at Zoho.

For separate private chats, enable Process new messages only, select a delivery project that owns the mailbox, then select Create a project chat for each Chat email. The model must search and read the mail. Each new question with subject Chat gets a separate local model request containing only the question and fixed instructions. Each saved chat contains the question and local answer. This option replaces the project summary for that run. It does not grant permission to send mail. The local answer can differ from an independently authorized outgoing reply.

Automatic Talk2Machine replies are off by default. Grant reply access for one inbox. In the agent editor select that mailbox, Search Mail, Read Mail, Process new messages only and Automatically reply to new Chat emails. Confirm the mailbox separately before saving. Editing YAML alone cannot authorize a send. The saved agent schedule controls when the rule runs.

Only initial runs can use this rule. The model must search and read the message before delivery. The message must have arrived after confirmation and have the subject Chat. When completion checks pass, a separate request sends only the incoming question and fixed reply instructions to the selected local model. It can choose to skip or reply. The sender and inbox come from the original message. GPUI rechecks current permission, pause state and message contents before sending. Revoking the reply grant disables automatic delivery and stops the affected schedule. A claimed delivery cannot send a second time, even on a retry. For an unconfirmed receipt, check Zoho Sent.

Email Processor uses the selected model with explicit text and instructions. It has no account access. The inspector retains the nested request, response and tool result. Search Mail and Read Mail have separate grants.

The macOS bundle includes a separate signed document reader. Document Reader and Census Reader accept a file in a granted folder or a public URL supplied by the user, a configured source or a search result. The helper accepts bytes on standard input. OCR can misread names and dates. Verify them against the source. With the bundle present the visual test command also tests text extraction and OCR using an in-memory PDF.

When a chat or agent has both Research Browser and Document Reader, the selected model can request `{"tool":"document","action":"screen"}`. On macOS this reads the visible part of the isolated research page at its current zoom and scroll position. GPUI checks that the text, title, controls and page dimensions still match the selected source. The source record includes the URL, position, confidence and OCR text. GPUI discards the image. The operation has no access to the desktop or to manual Workspace pages. Scans must be embedded in the supplied HTML or read directly by URL with Document Reader.

Open Page and Research Browser follow up to four redirects on the same HTTPS origin. Each hop must pass the address checks. The receipt preserves the requested address and reports the final URL. Relative links use the final document address. Plain text and JSON stay literal.

Research Browser uses a separate run-local session. After a browser assistance request ends, Flow shows the request time and outcome. Select an event to inspect its timestamp. A model can select visible Next and Previous buttons with numeric page parameters on same-site public GET forms. A visible submit button can select a root-relative search path on the same site. A change to POST, another origin or a new window is unavailable. The request includes the selected page and fields the model filled. It excludes hidden fields and other submit buttons. The public HTTPS reader loads a UTF-8 page up to 1 MB. WebKit inspects it without page scripts or network access. The model can inspect controls, fill short public search terms, submit same-site GET searches, follow same-origin links, scroll, zoom and capture text. The tool stops at access challenges. It has no access to the interactive browser session or cookies. When Research Plan is enabled, a successful inspection saves the complete public page text with a version ID in the local run record. Only the requested excerpt and controls go into the next model request. Cached excerpts do not count as fresh checks. Without Research Plan, saving the full text requires Capture. The model may request assistance for the current page or an approved public URL. Select Workspace · Action needed to review the address. Press Enter in the address field to open it manually. At the requested address, select Resume research to inspect a local copy of up to 200,000 characters of rendered text. Check it for private information before selecting Share page and resume or Save and share page. This sends the reviewed text to the current task. Inspect reads further excerpts. Research Plan saves a source version if enabled. Back discards the review. Share excerpt passes only your typed text as an unverified contribution. Resume research without a loaded page returns no text. Cancel task ends the request. The run timer pauses during assistance. The assistance timeout is five minutes, or the configured Google timeout for a pending Google search.

Family tree → Imports accepts a private UTF-8 GEDCOM file or manually entered records. Find an imported person by name, date or GEDCOM ID. Choose Imported person to see parents, spouses and children. Use Previous and Next to see more names or relationships. Replacing an import clears its sharing permission. The imported tree stays separate from the evidence graph. Only explicitly enabled hints can reach the owning research agent on an initial request. Exports include confirmed people and confirmed links by default. Export private tree includes provisional records. This is a basic lineage export. Free-text dates, arbitrary custom tags and unsupported relationships do not round-trip.

Family tree → Settings accepts alias groups with one group per line and a vertical bar between names. Only explicit groups can expand the root search. Multiple matches leave the root unresolved. Possible matches are private review suggestions and do not change person IDs, source evidence, approval status or sharing. The tree marks gaps within the configured search boundaries.

Family tree → Evidence shows additional citations for a saved person or relationship. Each citation requires the exact text and version of a source already read. An accepted contradiction reopens a confirmed record. Reopening a person also reopens their links. Dismissing a contradiction permits later confirmation. It does not restore prior approvals.

The optional local handwriting pass uses the quantized TrOCR-small-handwritten ONNX pair. Run `bash install-handwriting.sh /path/to/handwriting-v1` with a trusted local model directory, a Python 3.13 environment containing the required libraries, uv and rsync. The installer makes an independent offline copy. The reader checks raster census scans when the table recognizer did not return a table. It keeps candidate readings separate from the quoted source text.

The research database groups documents by source URL and content digest. Save Finding records a quotation against the version read. A receipt verifies the quotation only. It does not verify the conclusion. Context delivery checks for all selected saved context blocks in each task request. Goal assessments are separate requests to the selected completion model. Later reviews affect current scores while the saved run score remains unchanged.

## Visual checks

Run `npm ci` at the repository root before the first comparison. Run `python3 verify-views.py` for isolated desktop and narrow captures. The terminal check compares buffer text, cursor position and input modes with the local xterm.js package at three read sizes. GPUI uses the same Unicode 6 cell widths as xterm.js 6 for emoji, combining marks and wide characters. The check also compares the width table with the pinned package. The native renderer fits fallback glyphs to their assigned columns. See vendor/vt100/CHANGES.md for maintenance. The checker decodes every window and rejects unreadable, flat or incorrectly scaled frames. On macOS it converts the two opaque screenshots to sRGB at their original pixel sizes before comparing them. A one-channel difference still counts as a changed pixel. To compare a set of local reference PNGs, set BB_REFERENCE_DIR to their directory. Use the same route names, window widths and 748 pixel logical height. The checker reports missing references, different pixels and the mean absolute difference per color channel. A successful capture does not imply an exact visual match. Keep reference screenshots outside Git.

Build the test executable with `cargo build --locked --release --manifest-path Cargo.toml --bin koala --features snapshots`. Use `BB_VIEW=populated BB_WIDTH=390 BB_SNAPSHOT=/tmp/gpui-chat.png target/release/koala` for a synthetic chat. Use 1180 for desktop width. Run `python3 verify-views.py` on macOS for the complete fixture list. It builds the offline snapshot target, verifies rejection and repair of overflowing HTML for both website tools using a loopback fixture, and checks the PNG dimensions at 1180 × 748 and 390 × 748 points. The captures use a fresh temporary profile per window and a fixed light appearance unless the route starts with `dark-`. The capture build drives pending display frames if macOS stops scheduling redraws. The script prints the private temporary output directory. Screenshots confirm rendering. They do not establish exact visual parity or live service behavior.

## Agent connections

The imported tool list keeps earlier names for display. Opening a tool resolves its current editor by ID. Removed tools stay on the list. Importing history does not authorize any action.

For requests with tools, the model receives the tool instructions. The settings list uses the short summary. Native function parameters include the connection and command choices for the request. Context proposals for people and relationships can include a record and supporting evidence in both native and JSON requests. Each proposal still requires human review.

The model can issue one catalog decision with toolId and input in JSON mode. IDs resolve within the current selection. Unknown, disabled and ambiguous tools fail before execution. GPUI records the original model reply and the normalized action. The Page App Builder accepts a text brief and uses the generated name when the decision omits a title. Computer Use still requires individual approval. Native function calls retain their own protocol. Search Google and Search Engine return matches with links and per-request page IDs for catalog calls. The original results stay in the inspector. Website to Markdown returns savedFile only after it verifies a nonempty Markdown file in the configured output folder.

Add research tools selects the available search engine, Google search, crawler, research browser, document reader and research plan. It preserves existing selections. If the selection would exceed sixteen tools, the form keeps the original list. Older larger grants can still run and can be reduced.

Choose a provider in the native form. For multiple accounts or directories, select each grant individually. Refresh checks local configuration. Folder refresh requests the folder list for one selected mailbox. You can type a folder or save while these checks run. Changing the account selection resets the folder to INBOX. The editor ignores replies from a prior selection.

## webcrawler

Grant webcrawler to read up to five pages from one site. Supply one approved public HTTPS URL or search result reference. The tool checks robots.txt, follows links and redirects within the original site and skips nofollow links. The answer lists the pages read, failures and any page limit. Full text stays in the scoped research history. This tool does not change the Hyper Web Crawler queue.

## Read Sources

The model can select Read Sources in an authorized chat or run. Enter one public HTTPS address per line. A line can also contain a name, address and optional comma-separated path prefixes separated by vertical bars. Each line of match terms is required. Commas separate alternatives. Read Sources accepts HTML pages, RSS and Atom feeds, URL sitemaps and paginated study registry queries.

An explicit address must come from the current authorized sources, user input or a permitted discovery result. This operation samples up to ten entries without saving a baseline. A saved comparison tracks the last successful check for each agent, normalized address and set of filters. A failed source retains its prior checkpoint. A first successful check establishes a baseline. Publication links must stay on the selected origin. The reader permits up to four redirects within the selected HTTPS origin. It checks each address against stored blocks and keeps filtered articles within their selected paths. Each hop counts toward the request, time and data limits. In HTML, Read Sources selects the first article, main content or body and skips navigation, headers, footers and scripts. The inspector holds the change list. The model receives up to 40 changes per source with the full count.

## Research Plan

Status lists the current project or agent records, searches, graph, sources, rejected leads, questions and conflicts. Extract returns exact candidate passages. The model can record an entity, name, alias, lead, question, claim, finding or relationship. Claim values require a matching passage in an authorized saved version. Conflicting values open a question. Resolution requires a citation for that fact and a reason. The original evidence remains available.

For a Research agent, supported family links also create provisional records. New identities based on quoted names are local to the cited version. The tool cannot confirm identities or relationships. Text and relationship words alone cannot establish identity. Review the evidence in the research database. Use Search to refresh the database during a run.

## Tool groups

The first upgrade adds Web Research, Cited Research and Development once. Existing groups keep their IDs and memberships. Adding a group copies its tools into the draft. If a member is unavailable or the selection would exceed sixteen, the draft keeps its previous selection. Saving or deleting a group does not alter project or agent grants.

When an enabled family research plan matches the search terms, short model results can include up to three unverified source leads. The excerpts keep the matching text visible. Repeated weak matches can prompt review of a different branch or another configured search engine. The selected model chooses each action. A lead cannot confirm a person or relationship.

## Read recovery

Search results carry page references for one model task. The full address remains in the inspector. A reference does not grant access. Each tool validates the resolved address. For a compact Research task with Research Plan and Hyper Web Crawler, Research Browser and a single Read Sources URL can return a saved reference. The latest version must be under seven days old and have an exact citation. The reference has no live controls and cannot satisfy a direct check. A source list, a required check, native tool calls or a browser refresh bypass this cache. Compact Research Plan results include keys, relationships and version IDs. The inspector and cite action retain the original quotes.

When the repair budget permits, a failed read goes back to the selected model for another decision. Each failed call counts against the tool limit. Unchanged observations ignore timing changes. Writes, account actions, explicit user assistance and command execution do not use this retry path. Verification challenges block subsequent requests to the same search provider for the rest of that task.

New read evidence resets the repair count. File reads use character ranges for each file version and workspace. Search references and crawl batches can change without providing new evidence. A manual retry can compare against the selected run when its settings and grants still match. It starts with a fresh repair count and no reusable page references. A successful draft receipt can identify the connection, workspace, operation and authorized relative file path. The model must check current state before making another change.

## Tool settings

Edit a built-in tool to change its display name, seven-word summary and model guidance. Tool IDs, grants and validation stay fixed. Executable tools support no input, a safe whole number, JSON text, or a JSON string array. Older plain-text tools retain their original input mode. The model can supply only standard input. Only the tool editor sets the executable, fixed arguments and working directory. Running local commands still requires an enabled tool and a grant. The script editor and runner resolve relative arguments against the same working directory. An empty directory keeps the GPUI temporary directory default. Enter a home-relative directory such as ~/Scripts to save its absolute path. Each line is a literal argument, including a final blank line.

## Page App Builder

Supply a Workspace title and either a complete HTML document or a brief with the content for the page. The selected model receives the brief and any authorized Browser Checks in a separate request. It can make two revisions based on desktop and phone results. The Workspace title stays fixed across those revisions. The inspector records each generation request and response. Only a passing page can replace the saved version.

For small updates, enable **Update after a source agent finishes**, select a source and grant only Page App Builder. Leave connections, mail and project delivery empty. If this agent owns exactly one standalone Workspace page up to 16 KiB, GPUI includes its title and HTML in the selected model's request. This applies to manual runs and automatic updates. Private family previews, attached assets and follow-up questions are excluded.

GPUI checks the current page at desktop and phone widths and supplies any layout issues it finds. The model can submit up to 16 literal find-and-replace edits in one `save_page` call. Each match must be unique. GPUI applies the edits together to the original page, checks both widths again and keeps the old version if an edit is invalid or the layout fails. The run inspector shows the model’s edits and the results of the checks.

The default limit for generation and repair is 180 seconds. The tool editor accepts 1 to 1,800 seconds or No limit. An agent's own time limit still applies. Stop interrupts active model transfers for that job, including generation, review and repair. It keeps partial replies in the inspector. A connection in progress still has a four-second connect timeout. Pause waits for the next checkpoint.

## Agent follow-up questions

A follow-up uses the current model settings and tool permissions. It treats the saved task as history. With unchanged settings and access, the model can see up to 12 recent tool receipts from the preceding turn. These contain selected fields such as result counts and action names. Prior receipts cannot satisfy new checks. A question does not require another page save, project check, source sweep, evidence report, or assessment of the previous goal. New changes still undergo the applicable layout, check and draft requirements.

## Private family tree preview

In the agent editor, select **Private family tree preview**, one Research output and only **Page App Builder**. Leave connections, mail and project delivery empty. You can also grant read-only access to one linked people and relationships pair. The source must retain proposal rights to both. The preview includes current records that a person approved for that source. It requires the same ID and name to apply approval to a research identity, and both approved endpoints for a confirmed relationship. The private working records remain unchanged. Private builders receive only the local tree projection. Switching Off in Access removes both grants. Select **Update after a source agent finishes** to refresh the same Workspace page when a new person or relationship becomes visible. A status change alone does not start a private build. Each builder has its own pending update. The update waits for the source run to finish. Pausing automatic runs also pauses these updates. An automatic preview does not move the normal schedule. Approved changes to a linked pair can also trigger the selected update. Removing the research agent or a linked context clears the private grants and pauses dependent builders. Contexts → Runs includes the source agent ID and the last saved preview counts.

The selected model chooses a theme. The app adds names, relationships and confirmation status locally. The preview requires at least one visible link. It lists eligible people without links separately in the directory and does not infer relatives. A single saved Research Plan birth_year claim with matching evidence can supply the year. Conflicting birth years hide the person, except for the selected root. The root shows a warning without a year. A relationship is provisional until the link and both people are confirmed. Unresolved contradictions hide the disputed records. The preview action sends counts and layout results to the model. It does not send names, citations, notes or page source. The agent's own instructions and conversation still go to its model. GPUI checks desktop and phone layouts before replacing the page. Private trees cannot be edited or shared through the LAN service.

## Run Progress

Select Run Progress to require evidence keys. Use one key per line in the agent editor. Each key needs a supported or blocked entry with numbered receipts from the current run. A failed call can document a blocker. Repeating a key in the final answer, citing a progress note or using an earlier run does not meet the requirement. Receipts establish that a call occurred. The user still needs to assess the conclusion.

Status lists the latest 12 receipts by default. Use the tool ID and the previous page boundary to filter older results. The inspector retains the original requests, responses, errors and progress entries. A new run starts with an empty ledger. Existing agents with evidence keys need an explicit Run Progress grant.

## Design review

Page App Builder and Code Tool send generated web designs to the selected model for a separate review after the measured layouts and any supplied interaction tests pass. The review receives the brief, generated source and rendering measurements. It has no tools or chat history. The inspector records the findings separately from browser measurements. Invalid reviews fail the operation. The generator can revise the design twice in total.

WebKit checks both width and height. It samples after the page stabilizes, checks duplicate IDs, contrast, clipping, images and small touch targets, and checks for overlapping controls in the viewport. Measurements and model review cannot guarantee visual quality. Opening an existing local preview does not send its source for model review.

## Search Google

Edit Search Google to set the query template, language, country, result page, time range, SafeSearch and size limits. Include {query} once in the template. The model supplies search terms and an optional offset. Restore defaults changes the form until Save tool is selected. Existing result limits are retained.

The HTTPS reader and the default WebKit parser do not sign in or run page scripts. Some result pages may be inaccessible. A verification challenge stops automated requests to that provider for the task. If Research Browser is also authorized, the model can request manual assistance for the exact search address. The configured verification timeout applies to that request. A user response is marked unverified and cannot satisfy a direct source check.

## Research backups

The desktop app checks for a daily copy at startup and hourly. The first saved research data for each UTC day goes into the private research-backups folder under the GPUI profile. The app retains seven verified daily copies. The JSON files contain saved research documents, citations, research records, source history and crawler data by agent. They exclude chat transcripts, model settings, connection grants and agent instructions. They can still contain sensitive research. The files use local file permissions and are unencrypted.

To recover a copy without opening the app, run the GPUI executable with `--recover-research SOURCE NEW_FILE`. Use the path to a dated research backup as SOURCE. Recovery checks the checksum and document versions, creates a separate file and verifies the result. The destination must be new. Recovery does not import records, replace the active profile, grant access or start an agent.

## Run summaries

Workspace builds the Markdown report directly from the selected run. The report includes the latest answer when present, model requests, recorded token counts and times, tool operations, source versions, checks, failures and retries. Failed and interrupted runs can have reports without an answer. A proposed file edit is a draft until a matching save receipt exists.

Copy summary copies the displayed report. The operation list excludes request bodies and source text. URL fields omit credentials, the query and the fragment. The report still contains personal data if the answer, search terms, titles or other recorded fields contain it. Review the report before sharing.

## Recovery and unread chats

The GPUI profile records the start of an agent request before its worker starts. It saves requests, responses, tool results and decisions between operations. Reopening a profile marks unfinished runs as interrupted. It does not replay the interrupted work. Normal schedules keep their own settings.

A goal assessment accepts a single final JSON object, including after prose or in a Markdown fence. Only a Boolean met value and a nonempty reason of up to 4,000 UTF-16 units are allowed. The assessment includes a bounded list of completed tool calls. Failures have priority. It reports the number of failures and omissions. With repair attempts available, a malformed decision gets one format correction from the same model with the same evidence and no tools. An incomplete response cannot pass. Prompted JSON works without a server response format.

If only the goal assessment failed after a complete JSON answer, a first retry with unchanged instructions can request a fresh assessment from the same model. The agent, permissions, model settings and complete assessment request must match. The raw records identify the previous run and answer event. New instructions, incomplete answers, a recorded verdict or work that requires fresh evidence, context, mail or delivery use the normal retry path.

Retry opens the selected run and accepts up to 4,000 UTF-16 units of extra instructions. It starts a separate run. With matching settings, the model receives the most recent user request (up to 4,096 characters) and status information for up to 40 recent authorized operations. Historical operations cannot satisfy evidence requirements. An interrupted operation might have finished without a receipt. Check the destination before repeating a change. Runs saved before checkpoints were added retry with current settings and no historical results.

The bell groups unread results by local calendar dates. Mark as read affects one item. Mark all as read includes results outside the first 50. Archived items and Reflection stay out of this list.

## Private draft pages

Allow HTML pages in release drafts is off by default. Enabling it changes the connection grant. Select the connection again in the project or agent. Grant Page App Builder and Repository Release. The model can use the start action to get a workspaceId and mkdir to create one directory at a time. A save_page action with connection, workspaceId and path also stages the checked page in the private draft. Omit version for a new path. Replacement requires the current SHA-256 version from readPage and a writable path. Reading the page requires the read_file tool. The maximum is 40 changed pages of up to 512 KiB each. The files must have the .html extension.

The builder checks the destination before generation and again after desktop and mobile checks. An invalid page leaves the previous draft and Workspace preview in place. The draft diff includes changes to registered pages. The report, manifest and configured validation are still required to commit the draft locally. This does not modify the original repository or publish the site. Removing a connection or tool grant sends a stop request to affected workers. An operation that has already started can finish.

## Project Checks

The connection owns the executable, arguments and output paths. Project Checks runs in a separate process group under a macOS sandbox. It starts with a private temporary home and a fixed environment. The policy allows access to system programs and libraries, metadata and the configured readable locations. It denies network access and writes to the project Git directory. Output paths must be inside writable locations and cannot overlap immutable sources. Leaving output paths empty keeps the project read-only during checks. A check can write temporary files in its private directory. The executable has 120 seconds and 64 KiB each for standard output and standard error. A stop request terminates the process group. There is no unrestricted fallback.

For a release connection use the workspaceId of the open draft and grant Repository Release. Validation runs inside the draft. Keep transient outputs outside tracked source paths. A tracked change or unexpected untracked file invalidates the draft. The release commit repeats the configured check.

## Chat retries and timing

Retry beside an earlier message appends that message to the current chat and preserves the unfinished draft. Retry on the last failed user turn reuses the turn. You can retry that failure while the model status refreshes. Both paths use the selected model. For new failures, Retry checks the project, history, tool definitions and grants before restoring the last working messages. It preserves compacted history, completed tool results, page references, outstanding layout checks and the remaining tool-call limit. A lower current limit also applies. If a tool ran after the last saved request or a write remains uncertain, inspect the results and send a new message. Older chats without a retry record use the current project context. Messages from before a project move stay visible but have no Retry action. Each new response records which events belong to it. The speed in its footer uses total output tokens and elapsed time for that turn. Show metrics displays the recorded counts. Missing usage is never counted as zero.

## Exact file edits

Project Files is a separate tool for listing, reading, searching, creating folders, creating files and applying versioned patches. Earlier listing grants remain List Files. Select Project Files and the folder connection in a project or agent. File changes wait for review by default. To let the selected model save changes directly, select Allow Project Files to save without review in a trusted connection with explicit writable paths. This also applies to scheduled agents with those grants. Changes to access remove previous connection selections. Direct edits are unavailable for managed repositories and release connections. The tool checks the current grant and version again before saving. Website checks run before the save. The file panel shows changes from the current request. Hover over a file path or use Tab to see its saved lines. Press Escape to close the preview. The path remains available after the next request.

Grant Read File and Code Tool for the same project or agent. A patch requires the version returned by Read File, one exact match and its replacement. Empty replacement text deletes that match. The tool checks the complete proposed file, including any HTML, and preserves the original model action. Review shows the changed lines. Save checks the grants, target path and current file again before writing.

## Workspace navigation

Code appears for chats. Agent runs show Web page and the available Run summary. Close page keeps the saved page in Workspace. Use Page options to change the device or inspect the page. The address row identifies the local preview by its title. Back and Forward stay inside that preview. Enter opens a typed HTTPS address in the manual browser.

## Local website files

Local Preview and Browser Checks accept the entry HTML file and an optional list of supporting files. Use paths relative to the connection root. Each file must be in the entry directory or one of its subdirectories. The limit is 200 supporting files and 16 MiB total for the supporting files. Linked files, hidden asset names and files outside the read grant are unavailable.

Workspace saves a local copy of those bytes with the page. They remain in the private profile after the source files change. Only the files listed for that preview are available to the page. The LAN service excludes pages with bundled resources. Repeat Local Preview to refresh them. Both Local Preview and Browser Checks return an artifact ID. The same conversation can reuse the ID after restart. GPUI reads each file again using the current permissions. Changing the connection root invalidates the ID.

Page App Builder also returns an artifact ID for a generated Workspace page. Local Preview or Browser Checks can use it from the same conversation. A change to the title, content or owner invalidates the ID. Repository drafts, private trees and connected files use their own access checks.

## Agent YAML

The YAML tab opens on the name. Shared fields follow Koala's editor order and names. Tool and connection IDs refer to the GPUI profile. For matching built-in operations the catalog, editor and YAML use Koala tool IDs. Earlier GPUI keys still work. An existing custom ID takes precedence over an alias. To enable or disable a built-in tool, expand Tool ID in the editor. The workspace block holds GPUI settings for delivery, contexts, retrieval, source agents and private previews. This editor does not import an Electron agent or its credentials. Earlier GPUI YAML with a policy block remains readable.

The editor shows retryDelayMs in milliseconds. A null toolCallLimit uses the workspace setting. A zero toolCallLimit or runTimeoutMinutes disables the corresponding limit. The form preserves inactive values when you switch tabs. Switching to YAML or back does not start a run. The existing identity, run checkpoints and last execution stay outside the editable document.

## Project check status

Project Checks waits for the configured check by default. The model can set background to true for a single check in the current task. Status returns the result and its job ID. Log reads completed output in pages of 12,000 characters. Cancel stops the selected job. The app cancels unfinished checks when the task ends or loses its grants.

A later turn in the same conversation can read saved results with the same owner and connection settings. Only a successful check in the current task can satisfy its check requirement. A job without a final receipt appears as interrupted after a restart.

## Execution connections

In Project connections, select Execution and choose a Project Files connection. Add up to 20 commands. Each has a unique ID, an absolute executable path, up to 64 fixed arguments and a timeout of 1 to 1800 seconds. Output paths must be writable and outside immutable sources.

Grant both connections and Project Checks. The model sees command IDs and selects one for each run. It cannot override the executable, arguments, timeout or output paths. Release folders also require Repository Release and an open private draft. A change to either connection invalidates access to earlier check receipts. Existing single checks keep their original settings and 120-second limit.

## Repository connections

Select Repository in Project connections. Choose a Project Files connection for the Git root. Set the report and manifest paths, select named commands from linked Execution connections, and set one to five successful passes per command. Grant the project or agent all three connection types, Project Checks and Repository Release. An existing folder with built-in release settings keeps its previous behavior.

The model starts a private draft. Project Checks on that folder requires the draft ID. Code Tool cannot apply direct changes to the connected checkout through this grant. Page App Builder also needs explicit HTML access. When the model requests a local draft commit, validation runs the selected commands in the private draft. The first failure stops validation. A change to the required commands invalidates the previous draft. A successful commit stays local. The app does not publish it or change the source repository.

## Connection controls

Use Test on a saved connection. Project Files checks the canonical folder. Execution checks the folder, access rules and sandbox availability without running a command. Repository checks the local Git root and required commands. Model server reads the model list. YouTube and Cloudflare Pages use read-only requests after you press Test. Editing a connection discards pending test results.

Clear Enabled and save to keep the configuration and credentials while removing the connection from active use. The app requests cancellation of affected work, clears project and agent selections, and turns off affected schedules. Re-enabling does not restore grants or schedules. A disabled Repository keeps its Project Files connection restricted. Disconnect removes the saved connection and its associated credential.

## Folder creation

Use Files → New folder in a writable Project Files connection. Code Tool can request mkdir with a connection ID and a relative path. Review the path and choose Create folder. GPUI rechecks the connection, permissions and parent directory, creates one new directory, and opens it. It never merges or overwrites existing entries. Repository drafts retain their separate mkdir action.

## Chat folder

Files shows the current chat's private code folder. A new chat terminal starts in that folder even after you open a nested or external file. Switching files leaves that terminal running. A single external file does not grant permission to run it. A connected folder requires its own terminal permission. Choose a folder to enter it. Up one folder returns to its parent. The list shows up to 100 entries per page. It refreshes while the Files pane is active. Open files lists the last ten files for this chat. Select a name to switch files. Select Close and the file name to remove the current file from the list. Save or discard changes first. Changing chats restores the previous folder, open files and terminal for that chat. Generated programs keep their own directories. File actions use the native editor and its existing save and run commands.

Opening a chat folder does not add a model connection or a tool grant. The list omits internal metadata and symbolic links. Opening a file checks the current chat and rejects linked files. A manually selected external file remains outside the chat folder.

## Chat actions and project tools

Choose the menu on a chat to move, archive or delete it. General (new project) creates General in the same workspace only after you choose Move. The current chat retains its history. Its previous project context stays outside new requests. Select the chat title in the header to rename it.

Show Project Tools lists the project's tools in saved order. Unavailable tools remain visible. The dialog shows when the chat has disabled tools. Edit project tools opens the project editor. A draft project starts with the name General.

## Search rate limits

When a search returns HTTP 429, the inspector and the model receive a UTC retry time. The wait starts at one minute, doubles on repeated limits and stops at 15 minutes. A successful search clears the wait even if the results are empty. GPUI tracks this per chat or agent, tool and engine for the session. Existing host request intervals still apply. Only the model can select another enabled source.

## History and retry

Manage chats and Manage runs show the owner, Active and Archived tabs, timestamps and one selection action. Changing tabs clears the selection. An agent and a project with the same ID retain separate history. Retry opens a resizable instructions field and validates the 4,000 character limit before a new request.

## Requests and responses

Under **Stream events**, select **Field** to inspect one field across the recorded event pages. **Occurrence** uses the original event number and JSON Pointer path. **Copy value** copies the selected value. **All fields** restores the raw event pages. Large or deeply nested schemas can exceed the field index limit. Raw pages remain accessible.

Expand the inspector to fill the window. Search is case sensitive. It checks the saved JSON and decoded values in collapsed turns. Select a turn to show or hide its records. Each model request stays with the adjacent usage, response and tool calls. Token totals mark missing counts. Copy run records copies the complete event list in its saved order. Closing a record returns to the current filter.

Show line breaks expands JSON newline escapes for display. It leaves literal backslashes intact. GPUI saves the choice in its own profile. Copy uses the unmodified JSON or exact model response.

## Research coverage

Research Plan → Extract and the evidence browser use the same literal passages. Census tables can suggest links to a named head of household. Blank rows, dwelling changes, unidentified heads and missing roles end that group. Marriage entries use the bride and groom labels for each parent. Biographical birth entries can provide two separately identified parents. All suggestions require review. A link still needs a model action, the original source version and an exact quote of up to 1,200 characters. No suggestion confirms a person or a relationship.

The 1950 Census Reader tool accepts a two-letter state code and a town or county for districts. For read, use a state code, an exact district ID and a sheet from 1 to 9,999. The default sheet is 2. Only a unique archive image can enter the document reader. A successful read retains the source URL, title, text, district, sheet and next sheet number. The lookup does not grant a new URL to other tools.

An active family plan with 1950 Census Reader, or with the saved 1950 Census search provider and Document Reader, can suggest another sheet in the same district. The suggestion uses successful reads by that agent. The plan's empty search limit also applies to consecutive sheets with no recognized target surname. If another search provider is available, the model must make a name search before another Census Reader scan. A run cannot read the same sheet twice through the two readers. History supplies hints and does not block the next run. Suggestions do not authorize a URL or run a search.

Research database → Coverage and Research Plan status (coverage) show the subject, property or direction of a link, reported value and review status. Cite compares supporting citations. Shared hosts, identical document versions, matching quotations and shared underlying records count as one possible source group, including indirect overlaps. Counts do not confirm identity.

Competing father or mother links open a question. Resolution requires a reason and a citation for that subject and role with a second distinct source group available in the current scope. The original alternatives stay visible.

When a quoted parent pair shares one final surname, Research Plan can retain a model-proposed name with that surname. It flags the inference, preserves the exact quotation and excludes it from independent support for conflict resolution. Extended family links require a matching role next to the relative's name.

## Timeline and identity review

Research Plan match checks names and aliases, including accent variants and a single edit in longer words. Only review candidates use approximate matching. Name checks for evidence still require the cited wording.

Research database shows timeline leads under Coverage and conflicting birth years or ambiguous identities under Open questions. Research Plan status accepts coverage, leads and review. Dates and names come from the authorized task and successful document receipts. Missing parent links are checked for up to three generations. This review never creates a person, merges identities, confirms facts or selects a search.

Candidate passages preserve initials, exact source text and the start of the next sentence. The source rating uses a saved classification first. Title and address hints are labeled as estimates. A rating never confirms a fact.

The document search ranks candidate passages by related terms, saved aliases and title matches. It retains exact text matches. A new search clears the old passage offset.

## Run result

Copy all requests and Copy all responses produce a JSON object with the run ID and an exchanges array. Each row identifies the saved event and any imported exchange index. An imported request snapshot is counted once. The complete run record remains separate. The clipboard can include private messages, files, instructions and tool results.

Page App Builder and Code Tool record each generated document's layout check before the next repair. The inspector shows the attempt, document, SHA-256, screen sizes and issues. Each model review has a separate result. A successful layout check alone does not mean that the model approved or saved the page.

Summary, Requests and Responses use saved data. Copy applies to the selected tab. Formatted and Raw JSON are available for either side. Formatted shows role cards and numbered lists. A named JSON section or fenced JSON block keeps the text before and after it. The payload Copy control for an imported model response returns the recorded text and native calls. The expandable record and Copy all responses keep the original provider response, including its stream events. Tool responses stay separate. The expanded record and clipboard use the same side. A tab change closes the record and resets filters and expanded cards. Imported runs preserve their own historical scope and original event positions. Expand the run record to filter tool calls and errors. Requests and responses opens the full inspector. Close returns to the selected tab. Run summary opens the report in Workspace.

## Model download

Add model streams Ollama status and progress. Cancel closes the dialog and interrupts the transfer. The server may keep partial layers. Only a success response triggers a model list refresh. A late result cannot switch a different server or interrupt an active request.

## Removal

Confirming Delete agent removes its schedule, runs, mail checkpoints, saved automatic reply consent, pending work and run ratings. Dependent agents lose their grant and pause automatic starts. A running request on either side must stop before removal. Existing ordinary chats, Workspace pages, saved files and research backups are retained. Cancel returns to the editor. The Save shortcut cannot confirm a deletion.

## Mail reader

Search with Enter. Load more appends results from the submitted search and checks the folder and mailbox generation. Select a message again to close it and discard its reply draft. Truncated messages cannot enter project context or automatic replies. Use the account name to manage that connection. Removing a project also disconnects its mail accounts. If a credential cannot be removed, the project stays available for a retry. Agents that use a disconnected account or deliver to a removed project pause their automatic starts.

## Context and shared memory archive

Context displays either the next scoped payload or the selected chat’s saved request. It supports both messages and input arrays. The original project path is retained when recorded. Imports require explicit project scope, a matching chat when identified, a saved payload, and a versioned export without shared memory to display a project-scoped request. A project move does not grant access to earlier messages. Legacy message counts can reconstruct an older preview, with the recorded memory and history boundary only. The shared memory archive supports read-only selection and copy. New email references use quoted fields and an untrusted-data warning.

## Connector settings

Select a project and a mail connection to open its native settings page. The Gmail inbox skips folder discovery when the folder selector is hidden. Closing the inbox discards pending results. A folder error stops the search until you retry. Back returns to the same project. Gmail supports IMAP or a Google desktop OAuth client. Expanding Google OAuth loads the session desktop client in the background. The secret stays masked until you select Show. Import JSON keeps the desktop client ID and secret in memory for this session. For manual edits, select Use for session or press Enter in either field. Connect Gmail requires saved values. Sign-in credentials for a mailbox remain separate. Updating a saved IMAP password requires the same account and host. Choose Add account to connect another mailbox. Leaving the page cancels pending sign-in and clears the password fields. The address and server for a new IMAP account stay in memory for that project and provider until connection, project removal or app exit. A provider request already in progress can finish, but its result cannot save credentials after cancellation. Talk2Machine keeps reply authorization separate from read access.

## Project file paths

Connectors → File paths adds one folder or a single text file to the selected project. You can enter an absolute path or use ~/ for the home folder. Selecting a connected file lists that file alone. Select its entry to open it. Opening a folder keeps the list in place. Opening a file scrolls to its editor. Access uses the read and write checks shared with chat. The default is Read and write, as in Koala. User-created paths do not grant shell access or execution rights. A single-file grant cannot list sibling files or expand to cover a replacement directory. The native editor supports text up to 1 MiB, checks for changes on disk before saving, and requires an explicit save or discard before leaving. Disconnect removes the selected project’s grant and preserves the files on disk.

## Tool removal

Tools and Groups share one Tab stop. Use Left or Right to switch between them, Home for Tools and End for Groups. The catalog lists saved custom tools first. Delete tool and Delete group open a separate confirmation. In Tools, Undo restores the most recently deleted tool without restoring project grants or starting agents. Cancel returns to the unsaved editor. Save and Delete check whether the saved version has changed. Deleting a tool removes its grants and pauses agents that used it. Undo restores the definition. Assign it again to enable access.

### Model provider selection

The Provider menu lists Custom server and enabled model servers. Add model server opens the connection editor. Saving a connection leaves the active provider in place. Selecting a provider checks its model list before changing the selection. Each saved server remembers its selected model. Returning to Custom server restores the previous direct address and model when available. Changing providers clears the separate first-decision model. An unavailable model on refresh keeps its selection until you choose another. Hosted OpenAI remains disabled.

### Project connection picker

Manage connections opens a separate native picker. Done, Escape and Command-S return to the project draft. Save the project to apply new grants. Editing a connection has its own Save action. Changes to access take effect immediately and remove obsolete grants, including selections in the draft. Page Up and Page Down scroll the connection list.

### Model failures

The run inspector records HTTP status codes and failure reasons for model errors. Diagnostics classify memory exhaustion, authentication failures and throttling without storing error bodies from failed HTTP responses. Streaming calls retain partial text in the inspector but reject actions when the response is truncated, filtered, interrupted or has an unsupported end reason. The same completion checks apply to local evaluation calls.

### Agent connector fields

The YAML editor uses connectors, fileEndpoints and connectorAccounts. A provider with one account uses its ID. Several accounts use a list of IDs. File paths stay separate from connectionIds. The editor checks each ID against its provider before updating the form. Existing GPUI YAML with workspace.mail remains readable. A new agent starts with the daily schedule selected. Saving an existing agent keeps its schedule unless you change it. The global pause also applies to new agents.

### Code file actions

Open the actions menu on a chat folder entry without switching the active file. Run in Koala terminal requires a supported script in that chat or a connected folder with terminal permission. Opening a single external file grants no shell access. The menu checks the chat, file version and path again before Run or Open in VS Code. Use Up, Down, Home or End to select an action. Escape or Tab returns to the menu button.

File runners use individual arguments for each supported extension. TypeScript uses Deno. C, C++ and Rust compile in a private temporary directory. A successful build starts the program in the same terminal session. The build directory is removed when the program exits or the session closes. The selected compiler or interpreter must be installed and available on the application’s PATH.

## Long conversations

The model worker measures the serialized request against a two-byte-per-token estimate, using the agent context length, the configured model setting or 32,768 tokens by default. For requests over budget, the selected model summarizes earlier conversation or completed tool turns in a separate request without tools. The newest task, system instructions, permission catalog, initial agent message and latest tool exchange stay intact. The summary is untrusted. It cannot replace tool receipts or authorize actions.

The context preview uses the same scoped messages and shows the first summary request when needed. The inspector records each actual summary request, response and usage. A malformed summary gets one correction attempt. A repeated failure or a request that cannot fit stops the run. The original chat is unchanged. This estimate does not check the server tokenizer.

## Run timing and context

New agent runs save the start instant, local UTC offset and time zone. The initial model request and completion assessment use that original date on retries, including after midnight or a time zone change. A follow-up question does not inherit this clock. For older GPUI runs without a saved clock, the first task message and the host zone at retry determine the original local day. A missing original timestamp or a retry cycle stops the retry.

Completed mail threads display each email with its answer. Run summary.md keeps the aggregate output after follow-ups. With Show metrics selected, hover over the report link to see totals.

Each new run keeps its effective limits and Computer Use setting. Its comparison uses the most recent finished, unarchived run of the same agent available at the start. Missing measurements stay blank or show an em dash. Browser timing counts only the next model request. A cached response is separate from a repeated capture.

Open Run summary in Workspace. Model timing shows the first content or reasoning token, total time and available provider measurements. An em dash indicates an unavailable value. The context tables separate estimated targets in tokens from measured message and tool bytes. Shared prefix bytes count identical consecutive messages from the start of adjacent requests with the same model and tool definitions. This measurement does not imply a server cache hit. Scroll wide tables horizontally. Page Up and Page Down move through the report.

## Evidence in the model request

Search descriptions and crawler excerpts shrink as tool messages and history consume the available context. The run inspector retains the complete tool result. Crawler reads continue at the next Unicode character. For passages, the match and next match keep their original offsets. The textOffset field gives the first character displayed in the excerpt.

For a saved local model connection with an explicit output limit, GPUI can ask the loaded GGUF tokenizer to count an oversized request before it summarizes any history. The preview shows the proposed count payload without contacting the server. Both status checks must identify the same idle model and context length. GPUI includes tool definitions, disables provider actions and reserves the configured output plus 512 tokens. An unsupported count or an identity change leaves the byte estimate in effect. A busy tokenizer can retry for up to five minutes within the run deadline. Pause and Stop also apply to the wait.

## Run comparison and recovery

Open Run summary in Workspace. Select Run summary.md to copy the Markdown. GPUI saves the report inside the workspace when the run ends. A follow-up replaces it after completion. GPUI derives older reports and reports larger than 1 MiB from the saved events. To export an unencrypted Markdown file, choose File → Save Run Summary As… or press Command+S on macOS or Ctrl+S on other platforms. Choose a new file name. It records tool errors and timings, agent context revisions, browser activity and continuation markers. Unavailable measurements stay blank or show an em dash. Incomplete research runs separate citation receipts with matching quotations from unverified search leads. No report entry confirms an identity or changes a research record.

## Active model availability

Model statistics use the selected server and model. Hover over Last response speed to see when the response finished. A failed statistics request clears the visible values until the next successful refresh. The latest measured rate and completion time stay in memory only.

At startup and on opening model settings, the desktop checks the selected model server in the background. The header indicates whether the server answered. The last model name stays selected through network errors or a missing model. An empty list from a reachable server makes Add model available. Refresh checks only the active server. Connect applies edits to the endpoint or key. No generation or tool execution is part of discovery. Tests and snapshots use synthetic connection states.

## Transcript selection

Drag over chat or agent messages to select displayed text. Double-click to select a word. Triple-click selects a paragraph, table cell or code block. Hold Shift and press Left or Right to adjust the selection. Command + A selects the transcript after you click in a message. Command + C copies the visible text with tabs between table cells. Escape returns to the message field. Use Copy response for the original Markdown.

## New model and run defaults

Model requests for tool generation, design review, mail processing and completion checks use the parent Ollama request’s context length and keep-alive time. Each request has its own instructions and output settings. The parent chat history and tool list stay separate. Compatible `/v1` APIs keep their own request format.

New profiles use Koala’s chat prompt, six tool calls per request and a context length of 32,768 tokens. Stored choices, including a blank chat prompt, take precedence. Agents use their own instructions. Coding and Research agents get the corresponding built-in guidance. No private chat prompt or project memory is added to an agent run.

The local compatible API receives the Thinking setting. It requests up to 4,096 response tokens or 8,192 with Thinking on, unless you set a different limit. The Qwen3 and Qwen4 sampling settings follow the selected model, including when a first tool decision uses a different model. Ollama receives the context length and a 15-minute keep-alive for agent tasks unless you configure another value.

New agents inherit the workspace tool-call limit. A blank Context tokens field inherits the workspace length. New overrides accept 1,024 to 262,144 tokens. Explicit tool-call and minute limits accept positive 32-bit whole numbers. Select No limit to disable a limit. Editing an agent keeps an existing explicit limit.

## Saved message details

A completed response includes its source checks and the original source and instructions for each program saved during that turn. The transcript displays 40 changes per page. Copy response includes all changes and the saved code. The display uses the recorded project or agent and event range. The saved model reply and subsequent model requests remain unchanged.

Code opens the latest generated program or Markdown file once in its own chat. An open folder, pending review or unsaved change prevents an automatic switch. The file remains available through Open generated file. Run instructions are display text. Opening a file does not run it.

New imports keep the recorded model name for each answer. Email sources shows the folder, query, search date and up to five subject, sender and date entries in the original project. GPUI ignores mismatched source lists. The disclosure omits message bodies and account identifiers. It does not grant mailbox access. It is excluded from model requests, browser sharing and the separate chat file. This does not remove content already in saved messages or historical requests. Previous imports do not gain missing fields automatically.

## Code highlighting

On macOS, install the root dependencies with `npm ci` before packaging. The desktop embeds the pinned Highlight.js library, filename rules and language definitions at build time. JavaScriptCore processes text in an isolated worker with no browser or application bindings. Source is never evaluated. The worker returns a color map with one byte per UTF-16 code unit and combines adjacent colors before painting. It checks the current file, text revision, Unicode boundaries and palette range. The editor accepts UTF-8 files up to 1 MiB. Files with unavailable grammars or parser errors retain the native Rust colors. Manual edits do not change model tool or release draft limits.

## Terminal status and keys

The status line shows the starting folder and changes to the process exit code when it finishes. Tab to the divider between Files and Terminal. Up and Down change the split by two percentage points. Home and End move to the limits. Escape cancels a drag. Double-click restores an even split.

Shift + Page Up and Shift + Page Down keep one row in view. Control + Insert copies selected text. Shift + Insert uses the existing paste checks. On macOS, Option characters such as ø go to the terminal without an extra Escape.

Terminal applications can query the cursor position, device status, terminal attributes, row and column count, cursor visibility, alternate screen, cursor keys, mouse modes and bracketed paste. Each answer goes only to the session that requested it. The terminal also reports its palette, foreground, background and cursor colors. Color queries cannot replace the theme. Dim text and selections blend with the underlying cell color. An answer leaves the scroll position unchanged. Terminal output cannot use these requests to read the clipboard. Control + Backspace sends a backspace. Control + 3 through Control + 7 send Escape through Unit Separator. Control + 8 sends Delete.

## Terminal mouse

Programs can request focus events for their own terminal with DEC mode 1004. Focus changes when you switch chats or open a dialog. Programs can select a blinking or steady block, underline or bar with DECSCUSR. An inactive terminal shows an outline. A full terminal reset clears these requests.

Programs can request X10, VT200, button motion or all motion events inside the terminal. The native view sends mouse buttons, movement and wheel events in the requested byte, UTF-8 or SGR format. In the alternate buffer, the wheel sends Up or Down when mouse reporting is off. Hold Shift to select or scroll locally. Finished sessions and scrollback stay local. Input goes only to the terminal opened in the current chat.

## Assistive technology

The native application exposes roles for buttons, text fields, toggles, tabs, selectors, the run report and the active terminal. The keyboard cursor follows the current control. A screen reader can focus fields in the active form. The app omits credential values from the accessibility value property. The verification suite checks role assignment, focus behavior and stale controls. Live VoiceOver testing remains open.

### Public search filters

Research Browser accepts public dates in YYYY-MM-DD format, finite numbers and exact select labels or values. Inspect returns 20 choices at a time. Pass the next choice offset to read more. A resized page keeps search values only while the form and controls still match. Read-only fields, download links and recognized sensitive parameters are excluded. A model still needs the public source grant. Site scripts stay disabled.

### Shared workspace updates

The browser shows a warning after ten seconds without a Workspace update or when the connection closes permanently. Reconnect checks the current version without submitting a message, saving a draft, requesting a file or starting an agent. Changes on the Mac still require review if the browser has unsaved edits.

Messages submitted from a browser have a Browser label on the Mac. If a reply fails, the browser shows a generic failure. Retry reply resubmits the last failed browser message to the selected model without adding another user turn. A draft stays separate. Retrying these messages on the Mac also excludes tools and connections. Earlier versions did not record the origin of messages. Only new browser messages have this protection on desktop retry.

To share a read-only copy, turn on Workspace sharing. Open a saved source or text file in the chat folder. Select Network sharing from the open file’s actions. In Network, check Share for the file. Anyone with the session sign-in can read that copy, including any private text in it. Review the contents first. Access to the chat stays separate. The browser cannot open other paths or run the file.

A shared chat shows the user’s exact text and formatted replies with headings, tables, code and labeled fields. Model output cannot activate links or load images in a shared browser.

A shared chat can also accept one file request. In Network, select Allow one file request under the chat. The browser user can enter a relative path in that chat folder. In Network, select Decline or Review file. Review opens Code on the Mac. Use the open file’s Network sharing action to share a copy after review. A request cannot start a terminal, grant folder access, or open a file on its own.

The copy stays in memory. New edits stay private. Uncheck the file to revoke access. Moving or archiving its chat, turning off Workspace sharing, and quitting also revoke access. A reader can keep text already received. The limit is eight files with distinct names, up to 256 KiB each.

A workspace save failure closes the network session and revokes its permissions. After recovery, start a new session and select what to share again. The saved network startup preference stays separate.

In an editable shared chat, page, project context or memory, you can keep typing while a save is pending. Select Save changes again to queue the latest explicit save. Text typed after that stays in this tab. A conflict stops the queue and keeps the current draft for review. Create chat, Send message, Retry reply, file requests and run requests never enter the queue.

Workspace sharing uses temporary permissions for each item. In Projects, select Context and Memory separately. Each field has its own edit permission. Editing either field changes the data available to future project requests. A context or memory grant gives no access to chats, model controls, tools, files or connection settings. A renamed project or a changed field rejects a stale edit. The browser retains unsaved text in the current tab. Legacy shared memory and Reflection are excluded.

Create one shared chat lets a signed-in browser create a single chat in the selected project. The browser can read and edit this new chat. It cannot send the draft to the model unless you later enable Send for that chat. Each creation needs a new grant. A draft does not change the active conversation on the Mac.

A run status grant shows the agent name, dates, status and request and tool counts for its active history. Select an individual answer to share its current text. It can contain private information. The browser receives no run instructions, tool records, error details or prior messages. A changed answer, a new follow-up, archiving the run or disabling run status removes the answer grant on refresh. Both permissions are read-only and expire with the network session.

Moving a chat to another project, archiving it or removing the owner of a shared page ends access after the next save. Select the item again to share it. The viewer receives an authenticated revision for its open item. An unchanged item, an unshared draft or a private event does not trigger a refresh. Unsaved edits and embedded pages keep a Reload button when the content changes. Turning off sharing stops future requests. It cannot recall copies already received.

### Source records in a review

The selected model receives a bounded list of completed source results when it reviews a goal. A history summary can also include a separate list in the next request when space permits. These lists come from the current request only. They retain page versions, offsets, access failures, source changes and video coverage. Search results remain unreviewed links. The omission count indicates records that did not fit. The full tool results stay in the inspector.

### New Python script

A project can select up to 16 tools. If you create a tool while the list is full, the tool stays in Tools. Remove a selection before adding it to the project. You can edit an older project above this limit and keep or reduce its existing selections.

Choose Tools → Add tool → New Python script. Choose Blank script or Website to Markdown, then select Create and open. GPUI creates a private Python file in its scripts folder, saves a tool with a fixed interpreter and opens the file in VS Code on macOS. Creation runs no script. If VS Code cannot open, the saved executable and arguments remain available under Edit.

Website to Markdown accepts one public HTTP or HTTPS URL as text and saves a Markdown file in the chosen output folder. When Search Google or Search Engine is enabled, the model can supply a search result reference such as page-1. Only URLs in the current request, configured sources or search results are accepted. Opening a page does not grant access to every link on that page. The default is Downloads/Koala Scrapes. GPUI also copies each successful Markdown result up to 16 MiB into the current chat folder. A name collision creates a new file. Open generated file uses the chat copy. The native source editor accepts files up to 1 MiB. Grant script access only to the intended project or agent. Changes made to the script on disk apply to subsequent calls.

### Model settings and local benchmarks

The context length, tool-call limit and system prompt have separate Save buttons. Set limit accepts positive whole numbers. No limit also applies to agents configured to use the workspace limit. A context length change alone leaves the generation parameters unset if no parameters were configured. The routine model and scheduled concurrency save on selection. Select the gear in Request settings to open Generation settings.

In Model server benchmark, type a model name or press Down in Model name to see suggestions. Enter selects a suggestion. Run benchmark starts the test. Model server benchmark retains the most recent completed report per engine. The report includes the three simulated tasks, tool selection accuracy, elapsed time, estimated successful tasks per hour, token rate when available and model memory when the server reports it. The benchmark sends fixed test prompts to the selected model server. It cannot execute the simulated tools. Stop prevents later tasks and discards an unfinished report. An in-progress network read can take until the timeout.

### Desktop menus and zoom

File, Edit, View and Window use GPUI actions. The application menu contains Settings and Reflection. Clipboard and undo actions use the focused GPUI editor. View → Reload refreshes a selected page, model list or tool catalog without restarting a run. Other screens redraw in place. Zoom uses 10 percent steps from 60 to 200 percent and resets on application restart. Actual Size restores 100 percent. Zoom affects the GPUI layout. Website previews retain their own device width.

### Saved mail answers

In a Talk2Machine inbox with reply access, **Save as chat** stores the selected Chat message text, the unedited model answer and the model request and response in the account's project. The local chat uses the normal profile storage. Its tools start disabled. A new private chat delivered through a mail agent can also supply its first answer when the authorized account, project and inbox checkpoint agree. The link stores a chat ID and a digest. Revoking reply access or disconnecting the account removes the link. The chat stays in the project.

**Reply with saved answer** opens review. Sending still requires **Send reply**, a fresh message check and the delivery claim. **Unlink chat** removes the association without deleting the chat. A moved, archived or modified source cannot supply the answer.

### Error details and preview recovery

The chat error banner stays above the composer. Select the message to inspect a saved error, or select **View model response** when the failed turn recorded one. Closing a detail opened here returns to the chat. Dismissal preserves the underlying run record. A request that failed before a response arrived cannot show a response from an earlier turn.

Saved previews track both the page ID and the owner. A failed load or terminated web content process offers **Retry opening page**. This creates a fresh view from the saved document and assets. It does not issue a model request or start an agent.

### Sidebar and Code shortcuts

Project actions opens **Edit project** or **Manage chats**. Agent actions opens **Run Now**, **Agent Settings** or **Manage runs**. Both menus support arrow keys, Tab, Home, End, Enter and Escape. They float over the list and leave row positions unchanged.

Use **Open generated file** in Code to open the most recent saved Code or Fab Lab program for the selected chat. The shortcut checks the chat, generation and file before opening. The file list retains earlier programs.

Agent connector selectors identify the mailbox by its saved ID. **Multiple accounts** keeps the individual account choices available. Changing the account selection resets the folder, cancels use of pending folder results and clears the draft reply confirmation.

### Tool files

**Open in VS Code** opens script files and file arguments from the saved command. It skips inline command text and symbolic links. The editor rechecks the tool revision and file list before opening. Changing a path requires saving it first. On macOS, both file and folder actions use the system launcher with the selected path as a separate argument.

Website to Markdown tools retain the output folder picker and **Open folder**. Existing scripts created from the earlier template are recognized when the file in the private scripts directory still matches the original bytes. For new successful conversions, expand the tool event in Requests and responses and select **Open Markdown**. The file must be a nonempty regular Markdown file directly in the current output directory. A stale tool revision blocks the action.

### Computer Use confirmation

Only one local Computer Use approval can be open at a time. The dialog names the requesting chat or agent, target app, requested action and model that will receive the result. Choose **Allow once** for a single action. **Deny** is the default. Return, keypad Enter and Escape deny the request. A refusal permits one model response to explain the denial. It blocks further actions for this request and keeps the run marked as failed. The inspector shows the confirmation status and time for the app. Stop and Pause cancel a pending approval. Already completed actions cannot be reversed by cancelling.

Inspect returns numeric control references. Press, fill and scroll take a reference from that inspection. A new inspection or an attempted control action invalidates all earlier references. The native control tokens stay in the current process. Older saved requests that used tokens cannot authorize actions.

### Computer Use demo

In Tools, select Demo beside Edit in the Computer Use row. You can also use Demo in its editor. Playback runs for 12 seconds inside the native window. No model, agent or Accessibility control session is involved. Focus starts on Play or Pause. Press Shift+Tab to reach the timeline or drag it to pause at a position. On the timeline, use the arrow keys for tenths of a second, Page Up or Page Down for 1.2 seconds, and Home or End to jump. Space toggles playback on the timeline and playback button. Escape returns focus to the button that opened the demo. Replay starts at zero. macOS Reduce Motion disables startup playback and interpolation between pointer positions.

### Saved reply delivery history

When you send an unchanged saved answer after review, Requests and responses can show the delivery status and time in the original chat. The app checks the account, link and first two chat messages again before attaching this receipt. Edited drafts and independent automatic replies do not count as delivery of a saved answer. An unconfirmed delivery still blocks another attempt.

### Navigation width

Drag the navigation divider or select it with Tab. Left and Right move it 10 pixels. Hold Shift for 50 pixels. Home and End select the minimum and maximum width. Escape cancels a drag. Double-click restores the default width for the window size. A narrower window temporarily limits the width without changing your saved preference.

### Saved websites

Selecting a chat or agent, opening Workspace or selecting Web page can reopen the last successfully loaded website for the current chat or agent. The browser task selector switches between a saved website and the current generated preview. Close page forgets the active website. Hiding Workspace retains it. An active browser assistance request takes priority. Starting the app does not contact saved websites. The Code and Web page buttons keep the selected mode separately for each chat and project until the window closes. Hiding Workspace suppresses automatic reopening until you select Workspace again.

GPUI stores public HTTPS addresses in a separate private file, `browser-pages.json`. On macOS GPUI encrypts this file with the existing workspace key. It migrates readable legacy locations on open. Older builds cannot read the encrypted file. Encrypted profiles can restore common search and pagination parameters and simple section IDs. Search terms can contain private information. Unencrypted profiles exclude all queries and fragments. Both exclude URLs with embedded credentials, common sign-in paths and assistance sessions. A URL path can still contain private information. Manual browsing uses a temporary WebKit data store. Hiding Workspace keeps the manual web view for the same conversation, including form state and history. Reopening it does not replay a sign-in request. The hidden site can still run scripts. Close page ends that session. Closing the page, changing chats, changing the project or quitting releases the store. Assistance requests and the research worker use separate sessions. Moving or archiving a chat removes its saved address. The addresses do not enter model requests, agent context, shared documents or workspace exports.

### Project and agent menus

Choose Manage chats from the project menu to open its history. Edit project keeps Remove project, Cancel and Save in the footer.

Press Down on a project or agent menu button to open it. Use Up, Down, Home and End to select a menu item. Escape returns focus to the menu button. Tab and Shift + Tab close the menu and move to the adjacent control. Resizing the window or scrolling the navigation list closes the menu. While an agent is running, the menu skips Run Now. Agent Settings and Manage runs remain available.

### Open Page in Workspace

Open Page returns the title, text and links from one authorized request. Workspace shows the text in a native reader. Back and Forward use saved results from that conversation. Select the address to open the live site in a temporary manual browser. A manually opened page cannot supply content to a model. The task selector switches between the reader, a saved website and a generated preview when available.

Open or close Workspace with Enter or Space. The Workspace button retains keyboard focus and reports the panel state. The view controls report the selected mode.

Hiding Workspace suppresses automatic opening for that conversation until you reopen it or restart. Close page clears the reader's list and keeps the original events in Requests and responses. Moving a chat to another project also clears the reader's list. A background result does not change the selected chat.

### Candidate passages

Select a quote to read the saved version from that position. Research Plan returns character offsets and unverified relationship suggestions for directly named people in a single clause. Adjacent sentences supply context only. A suggestion does not add people or links to a tree, change a citation or confirm a fact.

### Research Browser disclosures

Use click with the current control number to open or close a visible HTML details section. After a change, use the new list of controls and fill search fields again. Zoom and Document Reader screen restore the same open sections. Each page starts with its own state. This operation uses the saved markup and does not execute the site's scripts or make a network request. If the section contains an access prompt, the previous view stays in place.

### Back navigation

Back uses the view that opened the current page. Switching between Settings tabs keeps one history entry. Returning to Code restores the current chat's saved workbench after checking its grants. Connectors rechecks project and account IDs. Credentials and unsaved form contents are never copied into navigation history. Selecting a new conversation clears the trail.

### Research reports

An initial agent run with Research Plan must return saved citation keys in the order selected by its model. The model can select recent citations from this agent's saved records. It must save or cite other records during the turn. GPUI checks the receipt, source version and quote before it formats the report. Conflicts, provisional links and OCR sources carry review markers. A model that cannot obtain a citation can report a blocker. An unsupported report gets at most two correction requests to the selected model. The saved tool and time limits still apply.

With family research enabled, the run summary separates new people, new relationships and newly confirmed relationships. When none changed, the model must give a specific reason after the citation keys. Adding an unrelated note or saving a duplicate does not count. Follow-up messages keep their tools and allow ordinary prose.

### Family tree dialog

Tree, Queue, Sources and Settings share one scrolling dialog. Select a name to return to the top of the diagram. The person list includes details for repeated names. The diagram marks missing relationships with dashed borders. Open a row under Evidence to inspect or review a relationship. Sources groups saved records, imports and additional evidence.

### Private source records

Family tree → Sources → Records opens the manual lookup list from Koala. Open source sends only the catalog address to your default browser. FamilySearch and WikiTree allow manual lookup only. Other accepts a custom provider. Choose a local UTF-8 text file or a page of a PDF or image up to 24 MB. The signed document reader uses local OCR. Check the transcription before saving.

Saving a record keeps it in the agent’s private imports. Sharing starts off. Enabling it makes up to 260 characters available as an unverified lead on later runs. Removing a record stops future use. Existing requests and backups retain their contents. Replacing a GEDCOM requires confirmation and keeps private notes.

Identity review compares full names and saved aliases with the selected agent’s GEDCOM and source records. A match requires a GEDCOM entry or distinct texts on two different hosts. Different years or multiple imported IDs flag a possible conflict. Select a name to view the person. Review does not merge people, change sharing or send records to a model.

### Research queue

The first turn of a Research Plan run uses the saved branch queue. After the configured number of unsuccessful searches, the model can consider a different reachable person if rotation is on. Newly reachable people appear as private leads. A citation resets the count for the current run. If access fails or a captured source has no citation, the model can reconsider a blocker once within the existing tool limit. Only the model selects operations.

The saved queue uses the actual search terms in completed reports. It counts separate searches for each missing parent and skips ambiguous names. New links for that person reset the empty-attempt count. The configured threshold defers the person for two rounds. Branch rotation uses the last branch and recent results. Follow-up questions, failed reports and unrelated note changes cannot reset the counter. The run inspector retains the original tool results and the requests sent to the model.

Research Plan stores the second person’s role relative to the first in the research notebook. The family graph uses the first person’s role relative to the second. Opening an early GPUI graph corrects reversed Research Plan edges with generated plan IDs. This conversion preserves both IDs, evidence, confirmations and the original run log. Regenerate previously exported files and saved preview pages to reflect the correction.

Dictation inserts at the cursor in Message and Instructions. It replaces selected text and groups partial transcripts into one undo step. Typing, changing the selection, switching chats, changing editors or leaving the window ends the session. Speech recognition uses the device language and requires macOS on-device speech support.

Research database uses the same historical scope checks as model requests. Search saved evidence with up to 300 characters. The heading, search and results scroll together. Select a document to read the passage and select its URL to copy it. Expand Coverage for Copy JSON. Review and confirm people and relationships in Family tree. The database builds its search index in the background and ignores results after another search, a change of agent or a close.

## Inspect a saved run

Requests and responses remembers Flow, Formatted or Raw JSON. Flow groups messages, tool calls and measured times by turn. Open a field to inspect its source. If a field occurs in several array items, select the path for the item you want. Copy uses the recorded payload before display formatting. Expand Koala record to see the event metadata. A missing time or token count stays unknown.

Opening Run summary.md moves focus to the Markdown document. Use Tab to return to it. Select All and Copy stay in the active document when a conversation and a summary appear together.

Press Tab to focus the saved response, raw JSON, stream events or error record. Use the arrow keys, Home and End to scroll the record. Select All and Copy apply only to the visible record.

Run details uses the same payload controls. While a run is active, the inspector shows the current exchanges. Links to its summary and pages become available after the run stops. Open in Workspace selects a saved page for the run after checking its owner. A page that the same agent updated opens at its current version. Runs from before page IDs were recorded can show only their linked preview. The run summary opens in Workspace.


## Directory listings

Run details also reconstructs saved File list pages from an imported run. It keeps listing IDs and endpoints separate, marks missing or failed pages as incomplete and does not open the saved paths.

A list request without a path starts at the selected endpoint. One model decision reads the remaining authorized names in pages of 100. The model gets the combined names and exact returned entryCount. Each entry contains the name and a folder flag. The inspector retains the pages and offsets for the same call. A listing larger than 512 KB fails. Run summaries label partial results and include the names already recorded. Listing does not read file contents or grant access to another path.


Run summaries show the number of saved tool operations included in the retry request. Older retries without this count show Not recorded when the summary is regenerated. Run comparison uses the recorded time zone or UTC for runs without a clock. Run details uses the goal saved when that turn started. Earlier runs can show the assessment alone. The Email sources disclosure reads recorded message results in the same agent scope. It never reconnects to a mailbox. Copy summary includes message bodies only when Email sources is open. Requests, responses and raw records continue to contain the original tool data.

## Agent pages

Select Agents for the list. Select an agent name to see its schedule, controls and the latest 24 active runs. Show older runs loads 24 more at a time. The disclosure beside the name in the sidebar only folds the run list. Agent details opens the instructions and Edit control. Requests and responses opens the saved run inspector without changing the selected agent. Pause and Resume apply to the selected agent’s active run.

The sidebar shows five entries per project or agent. Show more adds ten and moves keyboard focus to the first new entry. Projects preserve manual chat order. Agents show the latest runs first. The sidebar and full run history have separate limits.

## Run transcripts

A new run saves the original instructions, goal and retry request for display. A later edit cannot change that display. The inspector keeps the exact messages sent to the model. Response labels use the model recorded for that turn. Older records without a model label show Model. Completed inbox questions appear with their saved answers only when a successful read in the same turn identifies the message. These display rows do not add mail to subsequent model requests.

## Imported requests and responses

Open Requests and responses in an imported chat. Flow shows each saved exchange under its original run. Nested model calls appear between the tool input and output. Search retains the original exchange numbers. Select a field to inspect its saved value. An imported exchange cannot authorize a tool, start a request or add to current usage totals.

New imports read regular requests and tool runs in completion order. GPUI reads compressed event lists with a 128 MB limit on the expanded lists for the whole import. An invalid stream stops the import before a save. An exact saved request snapshot remains in the project inspector. Requests and responses shows one copy of the same model call. GPUI links reply timing only when one completed run matches the text and time window. Failed and pending messages remain visible and are excluded from model requests. Previous imports do not contain records omitted at import time.

In Flow, open Messages to inspect JSON in a named section or a fenced block. Select a field to see its saved occurrences. Opening a result shows the recorded data without visiting the website. For imports, the run heading opens the original record. Browser checks show their recorded stages. The reply button opens the saved text even when the model returned a stream. Closing a detail restores the search and list position.

## One run from a shared browser

In Workspace sharing, share the agent’s run status. Select Allow one run with saved permissions. Anyone with the current session credentials can then start that agent once. This can use the agent’s existing tools, connections and delivery settings. The browser cannot change the task or read the answer with this permission. The Mac uses its selected model and the same checks as a local run. Its active chat stays open.

The permission ends after one start attempt, revocation or a session restart. Changes to agent settings, the model or connection configuration cancel it. A paused or busy desktop cannot accept the request. Check run status before granting another start if the browser loses the connection. There is no automatic retry.

## Saved chat responses

Show thinking displays the recorded reasoning before the reply. Show metrics displays a separate time, token rate and interval for each completed model response. The rate uses generation time when available. An average uses the request time. Without detailed metrics, the footer shows the full turn average when the total number of output tokens is known. The run inspector retains input and cache counts.

New history imports honor both archive flags, saved chat options and recorded response measurements. Imported errors can be copied. Failed and pending answers stay out of model requests. Earlier imports do not recover missing fields automatically.

## Run progress and formatted answers

Show metrics applies across the desktop. Each model step in the run transcript uses that step's clock and token counts. Incomplete streams do not contribute completed response measurements. The transcript uses the thinking setting in the recorded model request. A saved evidence key shows its latest recorded status in that turn. Changing the agent later has no effect on the saved display.

Chat and run answers keep explicit line breaks. Plain paragraphs of field and value pairs use aligned columns, with stacked labels on narrow screens. The renderer measures table columns and lets wide tables and code scroll horizontally. Copy code remains available on hover, keyboard focus and narrow screens.

## Research Browser navigation

For a short wrapper page with one visible frame, the reader can inspect one level of inline HTML with scripts and network access disabled. The wrapper URL identifies that source. A separate public page on the same origin appears as a link. The model must choose it before the reader requests the page. Sign-in forms still require manual assistance.

Search forms can open even when the page contains only controls. Empty text cannot be saved as evidence. Next, Previous, More results and View can follow a public GET path on the same site. The reader skips hidden fields. When there are editable fields, fill a search field before submission.

A numbered anchor scrolls to a visible section in the current document. The result starts at that heading if the heading is unique in the rendered text. Search values are retained. The model can open and close a public dialog or popover through a visible HTML command button. While a modal dialog is open, only its own controls are available. A password or verification prompt stops the action. Custom commands and page scripts stay disabled. Buttons for standard HTML popovers use the same disclosure action as details and summaries. Reinspect after a disclosure changes the controls. These actions use the isolated document and do not submit forms or execute page scripts.

## Reading a conversation

Select chat text to move keyboard focus to the transcript. Use the arrow keys, Page Up, Page Down, Home, End, Space and Shift + Space to scroll it, including beside an open Workspace. A check mark confirms a copied reply. On a wide touch display, the first touch reveals row actions for the rest of the session. They also stay visible when a screen reader is active.

## New conversations

Unsent text stays with the chat and its project. Moving a chat restores the destination draft or opens an empty composer. The workspace keeps inactive drafts until the chat or source project is deleted. They are excluded from the moved chat’s file copy and shared draft.

New chat uses the current project. Without an active project, Chats selects the root General project. Code selects the first Code project. If the destination does not exist, the app creates General in the correct area when you start a chat or send the first message. Before a chat exists, typing leaves history unchanged. The unsent text and chat options stay in memory for that area and destination until the first send or app exit. New chat opens a separate empty composer. Existing chat drafts still save with their chat. Showing project tools does not create a project. Starting a new conversation opens its project in the sidebar. Existing unfiled conversations and legacy sections stay in place.

Chats and Code each remember the selected conversation for this session. If you archive or remove it, the first available conversation in that area opens. On an empty screen, the tool and thinking switches apply to the first draft in that area. They do not change other conversations. Show metrics is a shared display preference.

## Live replies

The transcript uses the same layout for incoming and saved text. Scrolling up keeps the reading position while the model sends more text. Return to the last 12 pixels to follow updates again. New chat, switching to another chat and changes to tool use or thinking are disabled in the chat view during a reply. Workspace can still open another conversation while a page updates. Show thinking and Show metrics remain available. Agent settings remain editable.

## Interrupted replies

A failed direct chat stream keeps its partial answer and error in local history. A retry uses the current model, project context and permissions. It keeps the failed exchange in the inspector. An incomplete answer cannot become request history or appear in a shared browser chat. Tool decisions remain in the inspector. A retry of a browser message still has no tools. Moving the chat closes the old project's retry boundary.

## Release draft files

Project Files can list, read and search a release draft. Local Preview and Browser Checks can open its HTML and supporting files. Supply the Project Files connection ID and the workspaceId from Repository Release. Reopening an artifact checks the current grants and reads the draft again. Reads of a validated draft are allowed.

Enable Allow Project Files edits in release drafts before starting a draft to authorize mkdir, create and exact patches. This is separate from automatic saves in a connected folder. Only text, Markdown, JSON, CSV and TSV files within the writable paths are eligible. HTML uses Page App Builder and its own permission. Existing immutable files stay read-only. Stage without a report uses the saved report and generates the manifest. Commit reruns the required checks on the private clone. Editing a validated draft requires Revise. Connection changes invalidate existing draft access. No release operation pushes to a remote.

## Imported resources

History imports include recorded connection names and file paths in the chat tools panel. These labels do not open files, connect accounts or grant access. Old imports can recover labels from retained run records only. Select a generated program under File paths to inspect, copy, export or open its source.

## Workspace page access

The saved page list, previews, editor and layout reports use the current project, independent chat or agent. A private tree is available only to its agent. To create a page, select the plus button in the Workspace header while viewing the web page list. Saving opens the page and links it to the current chat. If a background update changes the saved version while the editor is open, save and delete stop to protect the newer version.

File change markers include successful Project Files writes in isolated drafts. Each marker uses the connection, workspace ID and relative path. The preview shows the starting line in each version. Older records keep the generic patch heading. Unchanged source text and local change previews stay out of model requests.

New Koala history imports restore the last run's saved file markers in File paths. A marker opens a read-only record. It does not resolve the path on disk. A new turn hides these historical markers. Imports retain up to 64 writes per chat and 200 lines or 24 KB per recorded diff. New imports keep the surrounding lines, original line numbers and recorded totals when the source includes them. The preview never reconstructs missing lines from the current file. An older patch that stored only text fragments has no absolute line numbers. Previous imports retain their original data. With the file marker focused, use the arrow keys, Page Up, Page Down, Home or End to scroll. Escape closes the preview and returns to the marker.

Run in Koala terminal can start one authorized file while the chat has a shell open. The program has its own terminal input, output and scrollback. Stop program returns to the original shell. After the program exits, select Return to shell. Switching chats keeps the two processes with the originating chat. An open external file still needs a folder connection with terminal permission to run outside the chat directory.

Search Engine reads result titles and descriptions from static HTML. It skips recognized ads, navigation, hidden elements and scripts. Only returned links enter the permitted discovery list. If a provider does not mark result links, the tool can still read ordinary links. Removing an engine focuses the following name, the previous name at the end, or Add engine for an empty list.

### First model

From New chat, Connect to model server opens the server address. Connect can save a local Ollama server with an empty model list. Add model opens the download dialog. A download requires a model name and an explicit start. A server change clears the old selection and routine model. A refresh on the same server preserves an unavailable selection. A saved local API connection still needs a supported model.

API key opens the optional credential field. Editing the address or closing either disclosure discards unsaved key text. Remove key deletes the saved key for the displayed address.

### Reading a filled search form

Document Reader screen restores search fields and selected options in the isolated Research Browser. Each value stays with its control, form and name. Restoration uses a private pipe and does not submit the form. A changed or inaccessible control stops the capture. OCR from a filled form returns screenText for navigation. It cannot supply a citation. Open the results or capture the original document to record source text.

New history imports can link a failed reply to its saved Error JSON. The importer checks the chat and project, question, error, message times and any partial answer. Ambiguous records stay in Requests and responses. A recording grants no tools and cannot supply a new model request.

Copy error beside a saved reply copies only the error message. Select the error to open Error JSON when a record is available. Copy error there or in a live banner can include the matching model response.

### Keyboard navigation in Code

Tab and Shift + Tab scroll the Files pane, chat folder list and Terminal controls independently. Show changes brings the first change into view. Selecting another chat, directory or page resets the folder list position.

The Workspace address field keeps an unfinished address when focus leaves the field and an earlier page finishes loading. Escape, an empty field on blur, or explicit navigation restores the displayed location. Changing owners clears the draft.

Workspace shows the status while reopening a saved website. A failed restore offers Retry opening page. Retry discards the failed browser session and reloads the saved address for the same chat or agent. Close page forgets the location.

### Preview addresses

A saved page has a read-only local address in Workspace. Select the address and press Command + C to copy it on macOS. It stays with the page through edits and renames. The address cannot grant access, publish a page or open a connection. A preview can load only the files supplied for that page. Model requests do not include the address field.

In Code, Escape closes a file menu and returns to the button. Tab and Shift + Tab move to adjacent controls. Release a divider to save its position. Escape cancels the drag.

The model response dialog counts model requests from the start of that run. A missing request cannot supply the model name from an earlier reply.

Search in Requests and responses also checks compressed events in the open chat. Stream events opens the first matching page. Searching stops when you change the query or close the dialog. An unreadable stream produces a warning.

### Earlier private tree previews

Workspace displays recognized older private tree pages with current controls. It reads only the embedded snapshot. This does not import a profile, change an archive, refresh facts or correct the direction of an old relationship. Rebuild the preview to include corrected records.

### Window controls and keyboard focus

Workspace and Requests and responses can enter native full screen. Escape restores the panel before it closes the view. A detail view or an active search handles Escape first. If the window was already in full screen, the panel leaves that setting alone.

Project, connection, tool and group editors expand inside the window. Restore returns to the size before Maximize. Expand from a maximized editor selects the wide layout. Closing a tool or group editor returns keyboard focus to its opener. Closing a direct error or response returns to the same message or banner if it is still available.

In new profiles, the default Web Research group includes a Website to Markdown tool when one is created. Editing a group or removing a member stops automatic updates. Existing groups and project permissions stay as saved. To grant the new tool to a project, select it in the project editor or apply the group and save.
