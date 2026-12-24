# Roster desktop app

Roster is a Windows desktop app where one person runs a small company of AI workers. Each worker is called a hand. A hand has a position, a record, its own channel, tools selected by position and sign-off rules. Anything that would leave the app waits for your approval. The company lives in a folder you own, with a local SQLite database inside.

The landing page in the repository root (`site` sources) is the design target. The app lives in `app/` and does not change the page.

## Stack

- Tauri 2 shell, React 19, TypeScript and Vite in `app/`.
- Rust core in `app/src-tauri/crates/roster-core`: SQLite (`rusqlite`, bundled), the model provider adapter, the approval gate, the board, the handbook and the update check.
- `app/src-tauri` exposes the core through Tauri commands and emits streaming chat events to the UI.
- One model provider interface (`ChatProvider`) with one adapter today: OpenAI-compatible chat completions with streaming and tools (`OpenAiCompat`). It works with OpenAI, OpenRouter, Together, Groq, Ollama's `/v1` endpoint, llama.cpp, vLLM and other compatible endpoints. Local endpoints do not need a key.

## Run it on Windows

Requirements: Node 22 or newer, Rust stable (MSVC toolchain), and the WebView2 runtime (already on Windows 10 and 11).

```powershell
cd app
npm install
npx tauri icon src-tauri/icon.svg   # writes src-tauri/icons from icon.svg (once)
npm run tauri:dev                   # desktop app with hot reload
```

Build installers (NSIS `.exe` and MSI):

```powershell
npx tauri icon src-tauri/icon.svg
npm run tauri:build
```

Installers land in `app/src-tauri/target/release/bundle/nsis/` and `app/src-tauri/target/release/bundle/msi/`.

The Windows CI workflow at `.github/workflows/app-windows.yml` runs the type check, the build, the Rust tests, the Tauri build and uploads the installers on every change under `app/`.

## Test

```powershell
cd app
npm run typecheck
npm run build
cargo test --manifest-path src-tauri/Cargo.toml -p roster-core
```

The Rust tests cover company creation, hiring hands, board moves, the approval gate and log, handbook rules and incidents, channel routing, settings and spend, the SSE parser, the OpenAI-compatible adapter against a local HTTP server (streaming, tool calls, error mapping, cancel) and a full chat turn with a real tool call.

## First run

1. Install Roster (NSIS `.exe` or MSI) or run the dev build above.
2. **Unsigned-app warning:** the Windows installers are not code-signed, so Windows SmartScreen can show "Windows protected your PC". Choose **More info → Run anyway** to continue. The source is in this repository, and the CI workflow builds the same installers.
3. Answer the four setup questions. Roster creates a company folder (default `Documents\Roster\<company>`) with `roster.db` inside it. You own that folder.
4. Open **Settings**, add a model provider (base URL, model, API key) and press **Test connection**.
5. **Hire a hand**, pick a position and a name, then talk to it in `# general` or its direct chat.

## Set a model key

1. Click **Settings** in the top bar.
2. Enter the **Provider base URL** (for example `https://api.openai.com/v1` for OpenAI, or `http://localhost:11434/v1` for Ollama).
3. Enter the **Model** name (for example `gpt-4o-mini`), then paste your **API key**. A local endpoint does not need a key.
4. Set the **Spend cap (USD)** and the token prices for your provider. Roster stops the team at the cap.
5. Press **Test connection**, then **Save settings**. You see a short confirmation toast. Every field is saved in `roster.db` and survives a restart and an app update.

## Where the company lives

- The setup screen asks three questions: what the company does, what you want off your plate, and the company name. It then creates a folder (default `Documents\Roster\<company>`) and `roster.db` inside it.
- The app remembers the last company folder in its app config folder (`company.json`). If the folder is gone at startup, Roster says so and offers setup again.
- Everything lives in `roster.db`: hands, messages, jobs, approvals, the sign-off log, handbook rules, incidents, settings and the API key. Nothing is uploaded anywhere except the model calls you configure, which go straight from your computer to that provider.
- The header shows an update check at startup and every six hours. It asks GitHub Releases for the latest release. When a newer version exists, the chip opens a dialog that lists what changed since the installed version, combines the notes of every release in between, and downloads and installs the Windows setup file.
- Data safety: the data file is `roster.db` inside your company folder, outside the app install folder, so it survives an app update and a restart. At startup Roster opens the database, runs a quick integrity check and checks the schema version. Older schemas migrate in place. If the file is damaged or newer than this app, Roster shows a plain error screen with an **Open data folder** button and a **Retry** button instead of crashing.

## Behaviour notes

- **Chat**: one channel per hand plus `# general`. In `# general`, mentions like `@mara` or `@finance` choose who answers; otherwise the Chief of Staff answers, or the first hand hired. Replies stream token by token and Stop cancels the request and keeps the text written so far.
- **Model replies are never faked**: there is no demo data and no canned reply. A missing key, a reached cap, an empty reply or a provider error shows up as a real error.
- **Approvals**: a hand asks for sign-off with the exact content through its `request_approval` tool. That creates a pending card. Approve records it, Edit changes the text and keeps it pending, Discard drops it. Every step is written to the sign-off log with who did it and when. Roster itself sends nothing outside the app.
- **Board**: `add_job`, `move_job` and `list_board` are hand tools. The user can add jobs and drag cards (or use the column menu on a card for keyboard use). Each job has exactly one owner.
- **Handbook and incidents**: the handbook starts with five rules and is editable in the side panel. Hands can propose rules. Incidents are logged when a hand reports one or tries to use a tool that is not on its record.
- **Spend**: each call adds estimated token use at the prices in Settings. The team stops when the cap is reached.
- **Accessibility**: keyboard-first controls, visible focus rings, ARIA labels, `prefers-reduced-motion` respected.

## Hand workspace, playbooks and schedules

Each hand has a **Workspace** tab (the Workspace view in the rail, or the Workspace button in a hand's chat header).

- **Real browser driver**: on Windows with the WebView2 runtime (already part of Windows 10 and 11), a hidden offscreen WebView2 window handles browser steps. Rust navigates it and runs small page scripts through WebView2's own `ExecuteScript`, so there is no extra browser engine, no paid API and no hosted browser. Steps can open a URL, read the page text, fill a field, click an element, wait for text, read a number and write a record. The driver only opens http and https pages on the allowlist, blocks local files and paths, checks where a redirect landed, stops a run after a 2 minute total limit with a plain message, and stops at once when you press Discard. The mock driver stays in the old tests.
- **Machine frame**: a narrow browser frame with a URL bar shows the live page the hand is on. The `embedded-webview` Cargo feature is on by default. If the hidden web view cannot start (for example a missing WebView2 runtime), the app says so in plain words in the frame and browser steps fail honestly; no page is ever faked.
- **Live steps**: while a run is going, the Workspace shows the step in progress, the page URL and the live frame. After a run, every step keeps the page URL and the result it really got. A run never claims a step worked unless it did.
- **Playbooks**: a named list of plain-word steps: open a site, read the page text, fill a field, click a button, wait for text, read a number, write a record. Steps can be reordered, renamed and deleted. A hand runs a playbook step by step; a failing step stops the run and names the step. `write_record` adds a real comment on the linked job.
- **Ask first**: a step marked "Ask first" pauses the run and raises a real approval card with the exact page and the exact action. Nothing continues until you approve; on approve the run continues from that step. Discard stops the run.
- **Schedules**: a job can have a schedule (every N hours or once a day at a local time). The job detail shows the next run and the last result. If Roster was closed at the run time, it catches up once on the next open, marks the run late, and writes the result on the job. A schedule runs one of the job owner's playbooks.
- **Allowlist**: **Settings → Allowed sites for playbooks** starts empty. A step that points at a site not on the list refuses to run and asks you to allow it; the Workspace shows an **Allow this site** button for the host, in the current task and in the run history.
- **Audit**: every playbook run, pause, approval, refusal, result, stop, schedule run and allowlist change is written to the Audit page with who and when.
- **Tests**: `crates/roster-core/tests/v010_tests.rs` covers a 3-step run to the end, a failing step named, ask-first pause/approve/discard, schedule catch-up once and late, a blocked site refused, and run records surviving a restart. `crates/roster-core/tests/v011_tests.rs` runs a playbook open, fill and read end to end against a real local HTTP test page, fails a click on a missing element by name, refuses a blocked host and blocks local file paths, stops a run past the time cap with a plain message, and stops a run at once on Discard.

## Browser preview

When the UI runs in a plain browser (no Tauri bridge), a small preview adapter in `src/lib/preview.ts` keeps the company in `localStorage`, performs local actions for real and refuses model calls with a clear message. It is only for design review; the desktop app always uses the Rust core.

## License

Roster is source-available under the Roster Non-Commercial License 1.0. See [LICENSE](LICENSE). The landing page in the repository root keeps its own license.
