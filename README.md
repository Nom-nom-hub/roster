# Roster

**Your company of AI hands.** Roster is a free, open-source desktop app that gives one person or a small company a team of AI hands with real positions, tools, sign-off rules and shared memory.

This repository holds the public landing page for Roster, plus the GitHub Pages workflow that publishes it.

- Live page: <https://nom-nom-hub.github.io/roster/>
- Repository: <https://github.com/Nom-nom-hub/roster>

## What is on the page

The page is one long, static landing page with fourteen sections:

1. **Hero** — "Your company of AI hands." with a download button, a demo jump link and a live-looking Roster window: hand sidebar, company channel, morning briefing, job board and an approval card.
2. **Work with hands like teammates** — the one-window home base, a group chat where `@finance` gets answered by the right hands, live desks, and a row of pastel hand faces.
3. **Everything you'd want in a teammate** — nine feature cards, each with a built mockup: own computer, teach once, memory, approval gate, schedules, any brain, shadow training, job reviews and clean firing.
4. **A real company, with real positions** — the org chart with six departments, a chief of staff hand, and a full position card.
5. **The team works together, and never oversteps** — a shared work board with claimed jobs, a handoff thread, shared memory and an activity log.
6. **The company grows itself** — a job opening written by a hand in chat, a Hire button, a new hand in the sidebar and auto-hire limits.
7. **It gets sharper every week** — the handbook a hand writes, with a new rule highlighted, an incident entry and observed patterns.
8. **Payroll you can see** — daily cost by department, a total and a cap slider.
9. **Dry run day** — an interactive timeline scrubber that plays a full fake day at 10x speed before going live.
10. **The company can serve your customers** — an inbox item, the Support desk picking it up, a drafted reply and a send approval.
11. **Ready-made companies** — three starter companies and five department packs, shown as templates to install and edit.
12. **Clear control** — four trust cards and an open-source banner showing the company folder.
13. **Your day** — a morning brief on the page and on a phone mockup.
14. **Closing CTA** — "Hire your first hand." with download and GitHub links, then the footer.

## Tech

- [Vite](https://vite.dev/) + [React](https://react.dev/) + TypeScript
- Plain CSS with custom properties. No CSS framework.
- Fonts are bundled locally with Fontsource: **Geist**, **Geist Mono** and **Instrument Serif** (all SIL Open Font License). The site makes no font requests to third parties.
- All product art, icons, hand faces and mockups are hand-built HTML, CSS and inline SVG. There are no stock images.
- No backend, no accounts, no cookies, no analytics and no tracking. The only outbound links are to GitHub.

## Run it locally

Use Node 22 (Node 20 or newer also works) and npm.

```bash
npm install
npm run dev
```

Open the URL that Vite prints, usually <http://localhost:3000>.

```bash
npm run build      # type-check, then build the static site into dist/
npm run preview    # serve the built dist/ folder locally
npm run typecheck  # TypeScript check only
```

The build output in `dist/` is a static site. It can be hosted on any static host.

## Publish it

The workflow at `.github/workflows/deploy.yml` builds the page and deploys `dist/` to GitHub Pages on every push to `main`. It can also be started by hand from **Actions → Deploy to GitHub Pages → Run workflow**.

1. Push the repository to GitHub with `main` as the default branch.
2. Open **Settings → Pages** and check that **Build and deployment → Source** is set to **GitHub Actions**. The workflow asks GitHub to enable Pages, but the setting must be allowed for the repository.
3. Watch the **Deploy to GitHub Pages** workflow finish, then open <https://nom-nom-hub.github.io/roster/>.

Vite uses a relative base (`base: './'`), so the page works under the `/roster/` project path without extra configuration.

## Before you announce a real download

The "Download for Windows" buttons currently open the repository's Releases page: <https://github.com/Nom-nom-hub/roster/releases>. No installer is attached yet.

When the first desktop build is ready, publish it as a GitHub Release with the Windows installer attached. The buttons will then deliver the download without a code change. To point them somewhere else, edit `RELEASES_URL` in `src/components/art.tsx`. The same file holds `GITHUB_URL`.

## Desktop app: what runs where

Roster is local-first. On Windows, two small programs run from the same install folder:

- **Roster app** (`roster-app.exe`): the window you see. It is only a client. It starts the service if it is not running and talks to it over loopback.
- **Local service** (`roster-service.exe`): the brain. It owns the SQLite database, hands, jobs, chat, approvals, records, schedules, files and backups for the company folder. It keeps running when the window closes, so scheduled jobs and running hand replies still finish and are saved.

The service listens only on `127.0.0.1`, on a port it picks. It writes the port, its pid and a local secret token to `service.json` in the company folder (`roster.db` and `service.log` live there too). Every service call requires the `X-Roster-Token` header with that token, so a random web page cannot drive it. No other network listener is opened.

Settings shows `Local service: running, port NNNN`, with Start, Stop and Restart buttons, a diagnostics line (data folder, database check, Ollama reachable or not, disk free), and a Windows switch to start the service when you sign in (off by default).

Ollama at `http://127.0.0.1:11434` is the default model provider. First-run setup checks Ollama, lists local models and lets you pick one. There is no account, no email and no key from us; a cloud key is optional and is never used unless you set it.

Everything stays in the company folder on this machine: database, files, logs and settings. There is no analytics, no usage ping, no crash upload and no call to any server of ours.

## Edit the page

| What | Where |
| --- | --- |
| Top bar, hero, home base | `src/sections/Top.tsx` |
| Nine teammate feature cards | `src/sections/Features.tsx` |
| Org chart, work board, hiring, handbook | `src/sections/Company.tsx` |
| Payroll, dry run, customer email flow | `src/sections/Operations.tsx` |
| Template catalog | `src/sections/Catalog.tsx` |
| Control, open source banner, your day, CTA, footer | `src/sections/Close.tsx` |
| Hand faces, icons, shared constants | `src/components/art.tsx` |
| Design tokens, type, buttons, top bar, hero, home base | `src/styles.css` |
| Feature card styles | `src/styles/features.css` |
| Company section styles | `src/styles/company.css` |
| Operations section styles | `src/styles/operations.css` |
| Catalog styles | `src/styles/catalog.css` |
| Control, day, CTA and footer styles | `src/styles/close.css` |

### Design notes

- Dark ground `#0B0B0D`, cards `#131317`, raised cards `#1A1A1F`, soft `#2A2A31` borders, warm off-white ink `#F4F2EE`, one soft coral accent `#FF7A52`.
- Seven bright pastel hand tones: brown, orange, red, green, blue, purple, pink.
- Cards use a 28px radius; content is capped at 1240px and centered at 1440 and 1920 widths.
- The type scale uses tight tracking on Geist, with Instrument Serif italic for the accent phrase in each heading.
- Every product mockup is decorative and exposes a full `aria-label` as `role="img"`, so screen readers get the point without reading hundreds of fake UI words.
- Scroll reveals use `IntersectionObserver`. With `prefers-reduced-motion: reduce`, all content is shown at once and animations are turned off. The dry-run player does not auto-play in reduced-motion mode.
- The top bar is fixed, starts transparent over the hero, turns solid on scroll, and collapses into a full-screen menu on small screens.

## Project layout

```text
.
├─ .github/workflows/deploy.yml   # build + GitHub Pages deploy
├─ index.html
├─ public/favicon.svg
├─ src/
│  ├─ App.tsx
│  ├─ main.tsx
│  ├─ styles.css
│  ├─ components/art.tsx
│  ├─ sections/*.tsx
│  └─ styles/*.css
├─ package.json
├─ tsconfig.json
└─ vite.config.ts
```

## License

MIT. See [LICENSE](LICENSE).
