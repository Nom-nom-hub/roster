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

## Browser preview

When the UI runs in a plain browser (no Tauri bridge), a small preview adapter in `src/lib/preview.ts` keeps the company in `localStorage`, performs local actions for real and refuses model calls with a clear message. It is only for design review; the desktop app always uses the Rust core.

## License

Roster is source-available under the Roster Non-Commercial License 1.0. See [LICENSE](LICENSE). The landing page in the repository root keeps its own license.
