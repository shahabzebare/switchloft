# Event fixtures

WAHA event envelopes per engine, at `<engine>/<event>/<case>.json` (spec P0-08).
Regenerate with `python3 tools/fixtures/events/make_synthetic.py`.

All files are **synthetic**: built from the examples quoted in `docs/research/`,
with `engine` and `environment` set per folder. Engine-specific `_data` is
**not yet recorded from real traffic** and is always `{}`; real recordings
replace these files in #42. Ids follow the docs' style (`11111111111@c.us`).

| Fixture | Source | WAHA version |
|---|---|---|
| `webjs/message.any/text.json` | research/receiving-chats-events.md §4.2; synthetic | 2026.10.1 |
| `webjs/message.any/reply.json` | research/receiving-chats-events.md §4.2 (replyTo.id is the bare id); synthetic | 2026.10.1 |
| `webjs/message.any/image.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §6; synthetic | 2026.10.1 |
| `webjs/message.any/voice.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §6; synthetic | 2026.10.1 |
| `webjs/message.any/document.json` | research/receiving-chats-events.md §4.2; synthetic | 2026.10.1 |
| `webjs/message.any/own-api.json` | research/receiving-chats-events.md §4.2 (source: "api" on own messages), research/sending-messages.md §2.3; synthetic | 2026.10.1 |
| `webjs/message.any/group-text.json` | research/receiving-chats-events.md §4.2, §6 (group sender as @lid), research/sending-messages.md §2.3; synthetic | 2026.10.1 |
| `webjs/message.reaction/add.json` | research/receiving-chats-events.md §4.4; synthetic | 2026.10.1 |
| `webjs/message.reaction/remove.json` | research/receiving-chats-events.md §4.4; synthetic | 2026.10.1 |
| `webjs/message.ack/read.json` | research/receiving-chats-events.md §4.3; synthetic | 2026.10.1 |
| `webjs/message.ack.group/read.json` | research/receiving-chats-events.md §4.3 (group form); synthetic | 2026.10.1 |
| `webjs/session.status/stopped.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `webjs/session.status/starting.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `webjs/session.status/scan-qr-code.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `webjs/session.status/working-me.json` | research/receiving-chats-events.md §2, §4.1; synthetic | 2026.10.1 |
| `webjs/session.status/working-timelock.json` | research/receiving-chats-events.md §4.1, research/sessions-auth-dashboard.md §4.4; synthetic | 2026.10.1 |
| `webjs/session.status/working-capping.json` | research/receiving-chats-events.md §4.1, research/sessions-auth-dashboard.md §4.5; synthetic | 2026.10.1 |
| `webjs/session.status/failed.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `noweb/message.any/text.json` | research/receiving-chats-events.md §4.2; synthetic | 2026.10.1 |
| `noweb/message.any/reply.json` | research/receiving-chats-events.md §4.2 (replyTo.id is the bare id); synthetic | 2026.10.1 |
| `noweb/message.any/image.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §6; synthetic | 2026.10.1 |
| `noweb/message.any/voice.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §6; synthetic | 2026.10.1 |
| `noweb/message.any/document.json` | research/receiving-chats-events.md §4.2; synthetic | 2026.10.1 |
| `noweb/message.any/own-api.json` | research/receiving-chats-events.md §4.2 (source: "api" on own messages), research/sending-messages.md §2.3; synthetic | 2026.10.1 |
| `noweb/message.any/group-text.json` | research/receiving-chats-events.md §4.2, §6 (group sender as @lid), research/sending-messages.md §2.3; synthetic | 2026.10.1 |
| `noweb/message.reaction/add.json` | research/receiving-chats-events.md §4.4; synthetic | 2026.10.1 |
| `noweb/message.reaction/remove.json` | research/receiving-chats-events.md §4.4; synthetic | 2026.10.1 |
| `noweb/message.ack/read.json` | research/receiving-chats-events.md §4.3; synthetic | 2026.10.1 |
| `noweb/message.ack.group/read.json` | research/receiving-chats-events.md §4.3 (group form); synthetic | 2026.10.1 |
| `noweb/session.status/stopped.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `noweb/session.status/starting.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `noweb/session.status/scan-qr-code.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `noweb/session.status/working-me.json` | research/receiving-chats-events.md §2, §4.1; synthetic | 2026.10.1 |
| `noweb/session.status/working-timelock.json` | research/receiving-chats-events.md §4.1, research/sessions-auth-dashboard.md §4.4; synthetic | 2026.10.1 |
| `noweb/session.status/working-capping.json` | research/receiving-chats-events.md §4.1, research/sessions-auth-dashboard.md §4.5; synthetic | 2026.10.1 |
| `noweb/session.status/failed.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `gows/message.any/text.json` | research/receiving-chats-events.md §4.2; synthetic | 2026.10.1 |
| `gows/message.any/reply.json` | research/receiving-chats-events.md §4.2 (replyTo.id is the bare id); synthetic | 2026.10.1 |
| `gows/message.any/image.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §6; synthetic | 2026.10.1 |
| `gows/message.any/voice.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §6; synthetic | 2026.10.1 |
| `gows/message.any/document.json` | research/receiving-chats-events.md §4.2; synthetic | 2026.10.1 |
| `gows/message.any/own-api.json` | research/receiving-chats-events.md §4.2 (source: "api" on own messages), research/sending-messages.md §2.3; synthetic | 2026.10.1 |
| `gows/message.any/group-text.json` | research/receiving-chats-events.md §4.2, §6 (group sender as @lid), research/sending-messages.md §2.3; synthetic | 2026.10.1 |
| `gows/message.reaction/add.json` | research/receiving-chats-events.md §4.4; synthetic | 2026.10.1 |
| `gows/message.reaction/remove.json` | research/receiving-chats-events.md §4.4; synthetic | 2026.10.1 |
| `gows/message.ack/read.json` | research/receiving-chats-events.md §4.3; synthetic | 2026.10.1 |
| `gows/message.ack.group/read.json` | research/receiving-chats-events.md §4.3 (group form); synthetic | 2026.10.1 |
| `gows/session.status/stopped.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `gows/session.status/starting.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `gows/session.status/scan-qr-code.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `gows/session.status/working-me.json` | research/receiving-chats-events.md §2, §4.1; synthetic | 2026.10.1 |
| `gows/session.status/working-timelock.json` | research/receiving-chats-events.md §4.1, research/sessions-auth-dashboard.md §4.4; synthetic | 2026.10.1 |
| `gows/session.status/working-capping.json` | research/receiving-chats-events.md §4.1, research/sessions-auth-dashboard.md §4.5; synthetic | 2026.10.1 |
| `gows/session.status/failed.json` | research/receiving-chats-events.md §4.1; synthetic | 2026.10.1 |
| `gows/session.status/passkey-required.json` | research/sessions-auth-dashboard.md §4.8; synthetic | 2026.10.1 |
| `gows/session.status/passkey-confirmation-required.json` | research/sessions-auth-dashboard.md §4.8; synthetic | 2026.10.1 |
| `gows/session.status/failed-temporary-ban.json` | research/sessions-auth-dashboard.md §4.12; synthetic | 2026.10.1 |
| `webjs/message.any/formatted-text.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §12.2 (WhatsApp formatting); synthetic | 2026.10.1 |
| `webjs/message.any/video.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.3; synthetic | 2026.10.1 |
| `webjs/message.any/location.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.4; synthetic | 2026.10.1 |
| `webjs/message.any/vcard.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.4; synthetic | 2026.10.1 |
| `webjs/message.any/reply-no-id.json` | research/receiving-chats-events.md §4.2 (replyTo.id may be absent); synthetic | 2026.10.1 |
| `noweb/message.any/formatted-text.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §12.2 (WhatsApp formatting); synthetic | 2026.10.1 |
| `noweb/message.any/video.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.3; synthetic | 2026.10.1 |
| `noweb/message.any/location.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.4; synthetic | 2026.10.1 |
| `noweb/message.any/vcard.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.4; synthetic | 2026.10.1 |
| `noweb/message.any/reply-no-id.json` | research/receiving-chats-events.md §4.2 (replyTo.id may be absent); synthetic | 2026.10.1 |
| `gows/message.any/formatted-text.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §12.2 (WhatsApp formatting); synthetic | 2026.10.1 |
| `gows/message.any/video.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.3; synthetic | 2026.10.1 |
| `gows/message.any/location.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.4; synthetic | 2026.10.1 |
| `gows/message.any/vcard.json` | research/receiving-chats-events.md §4.2, research/sending-messages.md §5.4; synthetic | 2026.10.1 |
| `gows/message.any/reply-no-id.json` | research/receiving-chats-events.md §4.2 (replyTo.id may be absent); synthetic | 2026.10.1 |
