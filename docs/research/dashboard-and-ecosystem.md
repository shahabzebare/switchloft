# WAHA Dashboard pain points and ecosystem / competitor scan

Research date: 2026-11-26. Scope: what the built-in WAHA Dashboard does today, where it falls short (from docs, changelog, the dashboard source code and GitHub issues), what third-party UIs and comparable products exist, and what would make a native desktop client clearly better.

---

## 1. The current WAHA Dashboard

### 1.1 Where it lives and how it is built

- It is served by every WAHA server at `/dashboard` (event monitor at `/dashboard/event-monitor`). The Apps jobs board is a separate page at `/jobs`, and Swagger is another separate UI at `/`.
- **The source is public.** It lives in [`devlikeapro/waha-hub`](https://github.com/devlikeapro/waha-hub) under `ui/`. It is a Nuxt 3 / Vue 3 SPA built with PrimeVue 3, Pinia, axios and chart.js. The build artifact is in [`devlikeapro/dashboard`](https://github.com/devlikeapro/dashboard) ("bundle only"), and WAHA's Dockerfile downloads it by a pinned SHA (`waha.config.json`). The repo has no root license. `ui/LICENSE.md` is PrimeTek's MIT template license.
- History:
  - 2024.4: introduced for Plus.
  - 2024.6: added to Core.
  - 2024.9: server uptime/restart, environment variables, session metadata and bulk actions.
  - 2024.11: Event Monitor.
  - 2025.7: i18n.
  - 2026.1: API Keys.
  - 2026.3–2026.4: Chat UI improvements and media preview.
  - 2026.5: WEBJS e2e and disappearing-message settings.
  - 2026.7: Passkey pairing UI (needs a browser extension).
  - 2026.9: fixed the Chat UI not refreshing on @lid vs @c.us chats.
  - 2026.10: labels in the Chat UI.
  - 2026.6: all Plus features were folded into Core.
- Login uses `WAHA_DASHBOARD_USERNAME` / `WAHA_DASHBOARD_PASSWORD`, shown as a browser Basic-Auth prompt. Since 2025.10.3 the password is auto-generated and weak passwords are blocked. `WAHA_DASHBOARD_ENABLED=false` disables the dashboard.

### 1.2 Feature inventory (from docs + `waha-hub/ui` source)

The navigation has only four pages: **Dashboard (home), Workers (servers), Sessions, Event Monitor** (`ui/layouts/AppMenu.vue`). Everything else is a dialog.

| Area | What exists |
|---|---|
| Servers ("workers") | Add/edit/delete server connections (URL + API key). Connection status, version, "new version available" check, uptime, server environment variables, stop/restart server. A dedicated WAHA can act as a "single dashboard" for many servers. |
| Sessions | A table across servers with filters (status, server, name, me.id, metadata), column chooser, pagination (up to 500 rows) and a "hide duplicates" toggle. Create, start, stop, restart, logout and delete sessions, plus bulk start/stop. Session info, "me" info and a screenshot. |
| Login | QR image, pairing code steps, passkey steps (via a WAHA browser extension or a DevTools fallback script). |
| Session config | Webhooks (URL, events, retries, HMAC, custom headers), proxy, metadata key/values, ignore filters (status/groups/channels/broadcast), NOWEB store, WEBJS settings, e2e/disappearing messages. |
| Apps | Create and configure ChatWoot (incl. templates), MCP, Calls (reject calls), and Phone Numbers (generic/AR/BR/MX rules). |
| API keys | List, create and edit admin or session keys with scopes (2026.1, scopes 2026.4). |
| Event Monitor | Live WebSocket stream for **one selected server**. Filter by event type, session and free text. Pause, expand JSON, copy, download `events.json`. |
| Chat UI | A **modal dialog per session** (`SessionChatDialog.vue`): chat list, messages paged 20 at a time, send text/image/video/voice/file, ack ticks, media download/preview, labels (2026.10), group info and member tags. It shows a promo banner stating that it is an *example* of what you can build with the API. |
| i18n | Many locales (2025.7+). |

---

## 2. Pain points of the current dashboard

Each pain point is backed by the source code, the docs or GitHub issues.

1. **It is a web app that must be served by, and exposed from, the WAHA server.** Operators must publish an admin UI on the internet next to the API. Security was a top concern ([#890](https://github.com/devlikeapro/waha/issues/890)). It breaks behind reverse-proxy subpaths: it redirects to `/dashboard` instead of `/waha/dashboard` and hangs on "fetching resources" ([#1297](https://github.com/devlikeapro/waha/issues/1297), open).
2. **Server list and API keys live only in that browser's `localStorage`, in plaintext.** See `HubServerLocalAPI.ts`: *"Save in localstorage all information about servers"*. Opening the dashboard from another browser or an incognito window shows an empty dashboard ([#973](https://github.com/devlikeapro/waha/issues/973) open, [#1607](https://github.com/devlikeapro/waha/issues/1607)). Nothing syncs across machines or teammates, and the keys are not encrypted at rest.
3. **Login UX.** The browser Basic-Auth prompt defeats password managers ([#2109](https://github.com/devlikeapro/waha/issues/2109), open). There are recurring "can't log in" / "asks for credentials" threads ([#1598](https://github.com/devlikeapro/waha/issues/1598), [#1528](https://github.com/devlikeapro/waha/issues/1528), discussions [#534](https://github.com/devlikeapro/waha/discussions/534), [#1021](https://github.com/devlikeapro/waha/discussions/1021), [#1042](https://github.com/devlikeapro/waha/discussions/1042), [#896](https://github.com/devlikeapro/waha/discussions/896)). One bug had the dashboard sending the Swagger username as the `x-api-key` ([#2269](https://github.com/devlikeapro/waha/issues/2269)).
4. **The Chat UI is a demo, not a messenger.** It is a modal per session. There is no unified inbox across sessions or servers and no chat-list search. You can't reply, react, edit, delete, forward, pin or star messages, and you can't send polls, locations, contacts or stickers. There are no drafts, no notifications, and no keyboard flow. The UI itself says *"example Chats UI"*.
5. **Chat correctness issues.** LID vs phone-number chats were split and shown twice ([#1684](https://github.com/devlikeapro/waha/issues/1684)). The chat did not refresh on new messages for @lid chats (fixed in 2026.9.2). The WS indicator shows "disconnected" while sending still works ([#1147](https://github.com/devlikeapro/waha/issues/1147), open). Messages show "pending" for hours ([#2154](https://github.com/devlikeapro/waha/issues/2154)), and "Message not supported" placeholders appear ([#2056](https://github.com/devlikeapro/waha/issues/2056)).
6. **No screens for most of the API surface.** Contacts, groups (beyond an info dialog), channels, status/stories, profile, presence, calls, labels management and polls have no screen. The only way in is Swagger or curl.
7. **The Event Monitor is ephemeral and single-server.**
   - Events are pushed into an unbounded in-memory array (`EventTable.vue`).
   - Everything is lost on reload.
   - It shows one server at a time.
   - It has no persistence, time-range query, replay or "copy as curl".
8. **No logs** ([#646](https://github.com/devlikeapro/waha/issues/646), open). WAHA logs only to stdout, so there is no log API. There are also **no metrics charts**: WAHA exposes Prometheus `/metrics` (2026.8) and `/health` indicators, but the dashboard doesn't visualise them.
9. **Webhook UX gaps.**
   - Global (env) webhooks are invisible in the session config ([#929](https://github.com/devlikeapro/waha/issues/929), open).
   - After a webhook is changed via the API, you must hard-refresh the page to see it ([#550](https://github.com/devlikeapro/waha/issues/550), open).
   - Custom headers arrived late ([#488](https://github.com/devlikeapro/waha/issues/488)).
   - The ignore-filter toggles were displayed inverted and worded confusingly ([#1454](https://github.com/devlikeapro/waha/issues/1454)).
   - There is no webhook test or delivery log.
10. **Fleet operations are thin.**
    - You can't bulk-edit config (webhooks or proxy) across sessions ([#438](https://github.com/devlikeapro/waha/issues/438), open).
    - You can't export sessions to CSV/Excel ([#1003](https://github.com/devlikeapro/waha/issues/1003)).
    - You can't update all servers ([#642](https://github.com/devlikeapro/waha/issues/642), open; also [#419](https://github.com/devlikeapro/waha/issues/419), [#454](https://github.com/devlikeapro/waha/issues/454), [#574](https://github.com/devlikeapro/waha/issues/574)).
    - The version check confused users ([#651](https://github.com/devlikeapro/waha/issues/651), [#656](https://github.com/devlikeapro/waha/issues/656)).
11. **No desktop affordances.** There are no OS notifications, tray, unread badges or "always on" behaviour. A browser tab must stay open.
12. **Polish bugs.** The Copy button produced a different payload than shown ([#730](https://github.com/devlikeapro/waha/issues/730)). There were layout glitches and a request to make the session name copyable ([#1004](https://github.com/devlikeapro/waha/issues/1004)). App creation broke on `crypto.randomUUID` in non-secure contexts (2026.2.2).
13. **Context switching.** The Dashboard, Swagger (`/`), the Jobs board (`/jobs`) and Event Monitor are separate UIs with separate auth.

---

## 3. Recurring user requests (with sources)

- Persist dashboard servers/keys centrally or across browsers: [#973](https://github.com/devlikeapro/waha/issues/973), [#1607](https://github.com/devlikeapro/waha/issues/1607)
- A logs viewer in the dashboard: [#646](https://github.com/devlikeapro/waha/issues/646)
- Bulk operations, including bulk config changes (webhooks, proxy): [#438](https://github.com/devlikeapro/waha/issues/438)
- Show global webhooks in the session config: [#929](https://github.com/devlikeapro/waha/issues/929)
- Custom webhook headers in the UI: [#488](https://github.com/devlikeapro/waha/issues/488)
- Export sessions to CSV/Excel: [#1003](https://github.com/devlikeapro/waha/issues/1003)
- Update one or all servers from the UI: [#642](https://github.com/devlikeapro/waha/issues/642), [#419](https://github.com/devlikeapro/waha/issues/419), [#454](https://github.com/devlikeapro/waha/issues/454), [#574](https://github.com/devlikeapro/waha/issues/574)
- A real login page that works with password managers: [#2109](https://github.com/devlikeapro/waha/issues/2109)
- Work behind a reverse-proxy subpath: [#1297](https://github.com/devlikeapro/waha/issues/1297)
- Resolve LIDs and merge split chats in the Chat UI: [#1684](https://github.com/devlikeapro/waha/issues/1684)
- An API built for UI clients (chats overview with picture, last message, pagination): [#701](https://github.com/devlikeapro/waha/issues/701), [#791](https://github.com/devlikeapro/waha/issues/791), [#566](https://github.com/devlikeapro/waha/issues/566), [#573](https://github.com/devlikeapro/waha/issues/573)
- Show server env vars: [#319](https://github.com/devlikeapro/waha/issues/319)
- Publish the dashboard as static files / separately from the server: [#376](https://github.com/devlikeapro/waha/issues/376), [#574](https://github.com/devlikeapro/waha/issues/574)
- Multi-server management ("single dashboard, many servers"): [docs FAQ](https://waha.devlike.pro/docs/how-to/dashboard/), [discussion #1324](https://github.com/devlikeapro/waha/discussions/1324)
- Metadata on sessions and search by it: [#443](https://github.com/devlikeapro/waha/issues/443)
- Webhook URL not saved / lost after restart (users need to verify config visually): [discussion #1254](https://github.com/devlikeapro/waha/discussions/1254), [#1425](https://github.com/devlikeapro/waha/issues/1425), [#1539](https://github.com/devlikeapro/waha/issues/1539)

---

## 4. Ecosystem and competitors

### 4.1 Built on WAHA (direct competitors)

| Project | What it is | Strengths | Gaps |
|---|---|---|---|
| **WAHA Dashboard** ([waha-hub](https://github.com/devlikeapro/waha-hub)) | Official Nuxt/PrimeVue admin SPA | Covers the admin surface: sessions, config, apps, keys, event monitor, multi-server via one dashboard. Ships with every server. i18n. | See §2: a web-only demo chat, localStorage secrets, no logs/metrics, ephemeral event monitor, no notifications. |
| **Wahana** ([arifpribadi/wahana](https://github.com/arifpribadi/wahana)) | **Tauri (Rust shell) + React/TS** desktop client for WAHA *and* native WhatsApp (via `whatsapp-rust`). MIT. | Closest to our idea and very feature-rich: multi-server/multi-session, keys in the OS keychain, WS realtime, full message actions, media cache, in-chat search, export, groups/status/channels, scheduler, broadcast, auto-reply, webhook manager and event log, BYO-key AI, tray, notifications, auto-update. Handles WAHA quirks (short history pages, live messages missing from history, undecryptable placeholders). | Very new (repo created Oct 2026, ~1 star; the README's release link points to a repo that now 404s). macOS + Windows only, **no Linux**. Unsigned macOS build. The UI is still a JS/React webview. It is chat-first: no ops console (API key scopes, apps config, server env/metrics/health, workers fleet view) is advertised. Single maintainer. |
| **waha-tui** ([muhammedaksam/waha-tui](https://github.com/muhammedaksam/waha-tui)) | Terminal UI (Bun + OpenTUI). MIT, ~415 stars. | Polished WhatsApp-style layout in a terminal. QR/pairing login, polls, link previews, filters (unread/favorites/groups/labels), context menus, bulk message actions, OS notifications, WS realtime, XDG config with separate secrets. | Terminal only (no inline images/video), needs the Bun runtime, and a single WAHA URL in config. No admin/ops features (webhooks, apps, keys, metrics). WEBJS needs `tagsEventsOn` for typing/acks. |
| **DeskcommCRM** ([melgarafael/DeskcommCRM](https://github.com/melgarafael/DeskcommCRM)) | Self-hosted AI sales CRM on WAHA (Next.js 16 + Supabase). MIT, ~5.5k stars. | Shows strong demand for WAHA-based inboxes and CRM: pipelines, AI agents, shared inbox. | A heavy server stack (Postgres/Auth/Storage, 4 GB VPS recommended) with a Brazil/PT focus. Not a client or admin tool for WAHA itself. |
| Small WAHA inbox/CRM/dashboard repos ([waha-chatbotx-dashboard](https://github.com/craybull/waha-chatbotx-dashboard), [waha-inbox](https://github.com/bimaanzalta/waha-inbox), [WAHA-CRM](https://github.com/nmgconnects/WAHA-CRM), [ahl-messaging](https://github.com/ahl-official/ahl-messaging), [waha-stack](https://github.com/aviz85/waha-stack), [waha-demo-ui](https://github.com/goran9999/waha-demo-ui)) | One-off web apps | They prove people keep rebuilding a "proper inbox" on WAHA. | Mostly 0–8 stars, web-only, single-purpose, unmaintained or bespoke. |
| **ChatWoot via the WAHA ChatWoot app** ([docs](https://waha.devlike.pro/docs/apps/chatwoot/)) | Full omnichannel helpdesk fed by WAHA | Real shared inbox: agents, assignment, canned responses, contact notes, mobile apps, mature UI. Officially supported by WAHA. | A heavy stack (Rails + Postgres + Redis + Sidekiq, plus Redis on WAHA for apps). It is one inbox per session-app and was never meant for WAHA administration. It has a history of sync issues (duplicate conversations via @lid/@c.us [#1627](https://github.com/devlikeapro/waha/issues/1627), fromMe mapping [#2241](https://github.com/devlikeapro/waha/issues/2241)). It's overkill for a solo operator. |

### 4.2 Comparable gateways and their managers (non-WAHA)

| Project | Strengths | Gaps |
|---|---|---|
| **Evolution Manager v2** ([repo](https://github.com/EvolutionAPI/evolution-manager-v2)): React/Vite/Tailwind/Radix, Apache-2.0 with conditions | Polished instance management, a chat interface with search and media, and integration config UIs (Chatwoot, Typebot, OpenAI, Dify, Flowise, n8n, Evolution Bot). Configures event transports (webhook/WS/RabbitMQ/SQS/Kafka), proxy and env. Themes and i18n. | Evolution-only. Web-only. Connects to a single API URL (no multi-server). No unified inbox. |
| **Evolution API WebChat UI** ([repo](https://github.com/erancybersec/evolution-api-webchat-ui)): single-file vanilla JS, MIT, **archived June 2026** | WhatsApp-style inbox, reply/react/delete, bulk and scheduled sends, zero build step. | Polls every 3 s instead of using push. Credentials sit in localStorage or a plain `config.json`. The scheduler only runs while the tab is open. Single instance. Archived. |
| **WPPConnect Manager** ([repo](https://github.com/wppconnect-team/wppconnect-manager)): React/MUI, Apache-2.0, bundled at `/manager/` in WPPConnect Server | Multiple server profiles, session inventory (QR refresh, reconnect, logout, cleanup), chats/contacts/groups/media, authenticated realtime, admin vs session-restricted access, light/dark, mobile layout. | Web-only. Credentials are kept only in memory, so they must be re-entered on every reload. 20 MB attachment cap. No unified inbox. Needs a "Manager protocol 1" server. |
| **GOWA / go-whatsapp-web-multidevice** ([repo](https://github.com/aldinokemal/go-whatsapp-web-multidevice)) + [gowa-ui](https://github.com/aldinokemal/gowa-ui): Go, MIT, ~5k stars | A single Go binary (fast, light) with a built-in UI served at `/`, multi-device via `X-Device-Id`, HMAC webhooks and Chatwoot sync. | The UI is a basic API-console style, not a messenger. Web-only behind Basic Auth. |
| **OpenWA** ([repo](https://github.com/rmyndharis/OpenWA)): NestJS gateway with a bundled React dashboard, MIT | Dashboard-managed webhooks (HMAC, filters), API keys scoped by role/session/chat, and an audit trail. Pitched as a "free alternative to WAHA Plus". | The README describes no chat view. It is a gateway, not a client. |

### 4.3 End-user multi-account clients (UX benchmarks, not WAHA-based)

| Product | Strengths | Gaps |
|---|---|---|
| **WhatsApp Desktop (official)** | The reference UX. Calls. Native on macOS. | Since late 2025 the Windows app is a **WebView2 wrapper of web.whatsapp.com**: about 600 MB idle and 1.2–2 GB under use ([Windows Latest](https://www.windowslatest.com/2026/11/12/microsoft-wants-native-apps-on-windows-11-but-it-just-praised-whatsapps-web-wrapper-which-still-hits-1-5gb-of-ram-in-a-single-chat/), [PC Gamer](https://www.pcgamer.com/software/whatsapp-is-reportedly-becoming-a-dreaded-web-app-again-on-windows-11-with-ram-usage-increasing-to-a-claimed-2-gb-under-the-weight-of-all-your-spicy-group-chats)). Multi-account support is limited. No API, automation or server-side sessions. |
| **WA Premium Plus** ([repo](https://github.com/imbikramsaha/WA-Premium-Plus)): Electron + Baileys, MIT | WhatsApp-parity chat, global message search, time-zone-aware scheduler with a calendar, rules/auto-reply, broadcasts with safety limits and STOP opt-out, webhooks, multiple numbers, Linux builds. | Electron (heavy). Embeds its own Baileys session rather than using WAHA, so there's no 24/7 server and no fleet management. Unsigned builds. |
| **whatRust** ([repo](https://github.com/karem505/whatRust)): Tauri v2 wrapper of web.whatsapp.com, MIT, ~385 stars | Proves that the "Rust + system webview" pitch resonates. Isolated multi-account, tray badge, app lock, proxy. | Each account is a full WhatsApp Web page, so RAM grows per account. No WAHA or API features. |
| **Ferdium / Rambox** | Many services and accounts in one window. | Electron plus one Chromium page per account means heavy RAM. No WAHA. |
| **Beeper** (mautrix-whatsapp bridges) | A true unified inbox across networks with good multi-account UX and per-account filters. | Proprietary client. Cloud bridges raise privacy concerns. Not WAHA. No admin features. |

**Takeaway:** nobody combines (a) a native, light, cross-platform client (including Linux), (b) a WhatsApp-grade unified inbox across many WAHA sessions **and** servers, and (c) a real WAHA ops console (fleet, webhooks, keys, apps, events, health/metrics, logs). Wahana is the nearest threat on (a)+(b) but is very young, has no Linux build, is React-in-webview and is weak on (c). The official dashboard covers part of (c) and none of (a) or (b).

---

## 5. Differentiators for our desktop app

1. **A truly light native core.** Networking, WebSocket fan-in, caching, FTS search and media decode all run in Rust. The target is a small binary (tens of MB) and low idle RAM even with 10+ sessions, compared with 600 MB–2 GB for WhatsApp Desktop on Windows and Electron competitors. Publish the benchmark numbers in the README.
2. **Unified inbox across servers and sessions.** One chat list merged from every session on every server, with colour/avatar badges per session, per-session filters and a "reply from" session picker. Neither the official dashboard nor most competitors do this.
3. **Secure profiles, not localStorage.** Server profiles live in local config with API keys in the OS keychain. Profiles can be exported and imported encrypted to move between machines or share with teammates (fixes #973 and #1607). No Basic-Auth prompt, so operators can set `WAHA_DASHBOARD_ENABLED=false` and expose only the API (addresses #890 and #1297; subpath base URLs just work).
4. **A local SQLite cache with FTS5.** Instant start, offline reading and global message search across all sessions. Keeps live-delivered messages that are missing from server history, and **merges @lid and @c.us chats** through the LID↔PN API (#1684).
5. **WhatsApp-grade chat.** Reply, react, edit, delete, forward, pin and star. Polls, location, contacts, stickers, voice recording, drag-drop and paste. Drafts per chat, quick replies with `/shortcuts`, mentions, link previews, read/typing presence, labels, archive/mute/pin, and jump to date.
6. **Desktop affordances.** Native notifications per session or chat, tray icon with unread badge, start-at-login, global shortcut, Do-Not-Disturb, and a command palette (Ctrl/Cmd+K) with full keyboard navigation.
7. **A fleet ops console.**
   - Every server and session in one live grid with a status timeline.
   - Bulk start/stop/restart/logout **and bulk config edits** (webhooks, proxy, metadata) with a diff preview (#438).
   - Metadata search, and CSV/JSON export (#1003).
8. **A first-class webhook editor.**
   - Events picker, retries, HMAC and custom headers.
   - Global env webhooks shown read-only (#929).
   - Always reloads from the server, so stale config can't appear (#550).
   - A "send test event" action and a copy-as-curl button.
9. **Event Monitor 2.0.**
   - Multi-server.
   - A persistent ring buffer in SQLite with time-range queries, structured filters (event, session, chatId, JSONPath), pause/resume and NDJSON export.
   - Pin interesting payloads.
   - Replay an event to a URL to debug n8n or other webhook consumers.
10. **Observability.**
    - Parse `/health` indicators and Prometheus `/metrics` into sparklines (sessions by status, HTTP latency, errors).
    - Show server env, version per server, "update available" and an inline changelog (#642, #651, #656).
    - An optional **log tail over SSH/`docker logs`**, since WAHA has no log API (#646).
11. **API keys and Apps managers.** A visual scope editor for session keys, with one-click "create read-only or send-only key for a teammate or bot". Form-based config for ChatWoot, MCP, Calls and Phone-Number apps.
12. **A built-in API playground.**
    - Generated from each server's own OpenAPI spec, so it is version-accurate.
    - Requests run with the active session pre-filled.
    - Includes history, saved requests and copy as curl/JS/Python/Go.
    - Replaces the Swagger round-trip.
13. **Polished login flows.** QR with auto-refresh, pairing code with a phone-format helper, and a guided `PASSKEY_REQUIRED` flow. Desktop can't sign for the web.whatsapp.com origin, so this flow needs design work.
14. **Full screens for the rest of the API.** Contacts (check-exists, block, profile pics), groups (participants, admins, join requests, invite links, settings), channels (search, follow, view), status/stories, profile (name, about, picture), presence, labels and calls log.
15. **Optional automation, phase 2.** Scheduler, broadcast with safety limits (random delays, daily caps, STOP opt-out) and keyword auto-reply. Clearly marked as running while the app is open, and kept separate from server-side WAHA Apps.
16. **Open-source trust.** No telemetry or cloud. Signed and notarized builds for Windows, macOS **and Linux** (AppImage/deb/rpm/Flatpak). A delta auto-updater. Full i18n including RTL layouts.
17. **Team-friendly (later).** Shareable read-only "viewer" profiles using scoped session keys. Per-session agent assignment kept locally or in WAHA session metadata.

---

## 6. Sources

Local WAHA docs snapshot (scratchpad `dl/pages`):
- `docs__how-to__dashboard.md`
- `blog__waha-2024.4-dashboard-to-manage-your-sessions.md`
- `blog__waha-2024.6-noweb-store-dashboard-for-core-https.md`
- `blog__waha-2024-9.md`
- `blog__waha-2024-11.md`
- `blog__waha-2025-7.md`
- `blog__waha-2026-3.md`, `blog__waha-2026-5.md`, `blog__waha-2026-7.md`, `blog__waha-2026-9.md`, `blog__waha-2026-10.md`
- `docs__overview__changelog.md`
- `docs__how-to__development.md`
- `docs__how-to__observability.md`
- `docs__how-to__security.md`
- `docs__how-to__config.md`
- `docs__apps__chatwoot.md`

Web:
- https://waha.devlike.pro/docs/how-to/dashboard/
- https://waha.devlike.pro/blog/waha-2024.4-dashboard-to-manage-your-sessions/
- https://waha.devlike.pro/blog/waha-2024.6-noweb-store-dashboard-for-core-https/
- https://waha.devlike.pro/docs/overview/changelog
- https://waha.devlike.pro/docs/apps/chatwoot/
- https://github.com/devlikeapro/waha-hub (dashboard source: `ui/pages`, `ui/components`, `ui/services/impl/hub/HubServerLocalAPI.ts`, `ui/components/events/EventTable.vue`, `ui/components/chat/SessionChatDialog.vue`, `ui/components/chat/ChatPromo.vue`)
- https://github.com/devlikeapro/dashboard
- https://github.com/devlikeapro/waha/issues (the issues cited inline above)
- https://github.com/devlikeapro/waha/discussions?discussions_q=dashboard
- https://github.com/arifpribadi/wahana
- https://github.com/muhammedaksam/waha-tui
- https://github.com/melgarafael/DeskcommCRM
- https://github.com/imbikramsaha/WA-Premium-Plus
- https://github.com/EvolutionAPI/evolution-manager-v2
- https://github.com/erancybersec/evolution-api-webchat-ui
- https://github.com/wppconnect-team/wppconnect-server
- https://github.com/wppconnect-team/wppconnect-manager
- https://github.com/aldinokemal/go-whatsapp-web-multidevice
- https://github.com/rmyndharis/OpenWA
- https://github.com/karem505/whatRust
- https://www.windowslatest.com/2026/11/12/microsoft-wants-native-apps-on-windows-11-but-it-just-praised-whatsapps-web-wrapper-which-still-hits-1-5gb-of-ram-in-a-single-chat/
- https://www.pcgamer.com/software/whatsapp-is-reportedly-becoming-a-dreaded-web-app-again-on-windows-11-with-ram-usage-increasing-to-a-claimed-2-gb-under-the-weight-of-all-your-spicy-group-chats
- https://beeper.com/faq
- https://github.com/beeper
