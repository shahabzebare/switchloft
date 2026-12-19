#!/usr/bin/env python3
"""Writes the synthetic WAHA event fixtures and MANIFEST.md (spec P0-08, R1-R3).

Usage: python3 tools/fixtures/events/make_synthetic.py

Every payload is built from the examples quoted in docs/research/. Nothing is
recorded from a real server yet, so engine `_data` is always `{}`; recordings
replace these files in #42. Output is deterministic: running the script twice
gives the same bytes. Python 3.9+, standard library only.
"""

import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
VERSION = "2026.10.1"
START_MS = 1_767_225_600_000  # 2026-01-01T00:00:00Z, the mock clock's start

ME = "11111111111@c.us"
CONTACT = "22222222222@c.us"
GROUP = "120363000000000001@g.us"
GROUP_SENDER = "100000000000099@lid"
ME_INFO = {
    "id": ME,
    "lid": "100000000000001@lid",
    "jid": "11111111111:1@s.whatsapp.net",
    "pushName": "Switchloft Fixture",
    "reachoutTimelock": None,
    "messageCapping": None,
}
METADATA = {"user.id": "123"}  # the docs' example

RECEIVING = "research/receiving-chats-events.md"
SESSIONS = "research/sessions-auth-dashboard.md"
SENDING = "research/sending-messages.md"

ENGINES = {
    "webjs": {"browser": "/usr/bin/chromium"},
    "noweb": {"browser": None},
    "gows": {"browser": None},
}

CROCKFORD = "0123456789abcdefghjkmnpqrstvwxyz"


def ulid(ms, key):
    """A lowercase ULID: `ms` as its time, random bits from a hash of `key`."""
    rand = int.from_bytes(hashlib.sha256(key.encode()).digest()[:10], "big")
    value = (ms << 80) | rand
    return "".join(CROCKFORD[(value >> (5 * i)) & 31] for i in reversed(range(26)))


def environment(engine):
    return {
        "version": VERSION,
        "engine": engine.upper(),
        "tier": "CORE",
        "browser": ENGINES[engine]["browser"],
        "platform": "linux/x86",
        "worker": {"id": "waha"},
    }


def raw_id(n):
    """A bare WhatsApp id in the docs' style: AAAA…A plus a number."""
    tail = str(n)
    return "A" * (20 - len(tail)) + tail


def message(n, ts_s, **fields):
    base = {
        "id": f"false_{CONTACT}_{raw_id(n)}",
        "timestamp": ts_s,
        "from": CONTACT,
        "fromMe": False,
        "to": ME,
        "participant": None,
        "body": "",
        "hasMedia": False,
        "media": None,
        "ack": 2,
        "ackName": "DEVICE",
        "replyTo": None,
        "_data": {},
    }
    base.update(fields)
    return base


def media(full_id, ext, mimetype, filename=None):
    # The docs show /api/files/{fullMessageId}.{ext}; clients treat it as opaque.
    return {
        "url": f"http://localhost:3000/api/files/{full_id}.{ext}",
        "mimetype": mimetype,
        "filename": filename,
        "error": None,
    }


def message_cases(ts_s):
    """(case, payload, source) for message.any (R2)."""
    own_id = f"true_{CONTACT}_{raw_id(10)}"
    image_id = f"false_{CONTACT}_{raw_id(3)}"
    voice_id = f"false_{CONTACT}_{raw_id(4)}"
    doc_id = f"false_{CONTACT}_{raw_id(5)}"
    return [
        ("text", message(1, ts_s, body="Hi there!"), f"{RECEIVING} §4.2"),
        (
            "reply",
            message(
                2,
                ts_s,
                body="Sounds good",
                replyTo={
                    "id": raw_id(9),
                    "participant": ME,
                    "body": "Check this out!",
                    "hasMedia": False,
                    "media": None,
                    "_data": {},
                },
            ),
            f"{RECEIVING} §4.2 (replyTo.id is the bare id)",
        ),
        (
            "image",
            message(3, ts_s, body="Look at this", hasMedia=True,
                    media=media(image_id, "jpeg", "image/jpeg")),
            f"{RECEIVING} §4.2, {SENDING} §6",
        ),
        (
            "voice",
            message(4, ts_s, hasMedia=True,
                    media=media(voice_id, "oga", "audio/ogg; codecs=opus")),
            f"{RECEIVING} §4.2, {SENDING} §6",
        ),
        (
            "document",
            message(5, ts_s, hasMedia=True,
                    media=media(doc_id, "pdf", "application/pdf", "report.pdf")),
            f"{RECEIVING} §4.2",
        ),
        (
            "own-api",
            message(10, ts_s, id=own_id, **{"from": ME}, fromMe=True, to=CONTACT,
                    source="api", body="Sent from the API", ack=1, ackName="SERVER"),
            f"{RECEIVING} §4.2 (source: \"api\" on own messages), {SENDING} §2.3",
        ),
        (
            "group-text",
            message(6, ts_s, id=f"false_{GROUP}_{raw_id(6)}_{GROUP_SENDER}",
                    **{"from": GROUP}, participant=GROUP_SENDER, body="Hello group"),
            f"{RECEIVING} §4.2, §6 (group sender as @lid), {SENDING} §2.3",
        ),
    ]


def more_message_cases(ts_s):
    """(case, payload, source) for message.any, added for the ingest snapshots
    (spec M3-04, AC1). They are written after every other fixture, so those
    keep their ids and times."""
    video_id = f"false_{CONTACT}_{raw_id(7)}"
    vcard = ("BEGIN:VCARD\nVERSION:3.0\nFN:Jane Doe\nORG:Company Name;\n"
             f"TEL;type=CELL;type=VOICE;waid={CONTACT[:-5]}:+{CONTACT[:-5]}\nEND:VCARD")
    return [
        (
            "formatted-text",
            message(12, ts_s, body="*bold* _italic_ ~strike~ ```mono```"),
            f"{RECEIVING} §4.2, {SENDING} §12.2 (WhatsApp formatting)",
        ),
        (
            "video",
            message(7, ts_s, body="A clip", hasMedia=True,
                    media=media(video_id, "mp4", "video/mp4")),
            f"{RECEIVING} §4.2, {SENDING} §5.3",
        ),
        (
            "location",
            message(8, ts_s, location={
                # Received coordinates are strings (research sending §5.4).
                "latitude": "38.89372",
                "longitude": "-77.09697",
                "live": False,
                "name": "Our office",
                "address": None,
                "url": None,
                "description": None,
                "thumbnail": None,
            }),
            f"{RECEIVING} §4.2, {SENDING} §5.4",
        ),
        (
            "vcard",
            message(13, ts_s, vCards=[vcard]),
            f"{RECEIVING} §4.2, {SENDING} §5.4",
        ),
        (
            "reply-no-id",
            message(
                14,
                ts_s,
                body="Agreed",
                replyTo={
                    "participant": ME,
                    "body": "Check this out!",
                    "hasMedia": False,
                    "media": None,
                    "_data": {},
                },
            ),
            f"{RECEIVING} §4.2 (replyTo.id may be absent)",
        ),
    ]


def reaction(ts_s, text):
    return {
        "id": f"false_{CONTACT}_{raw_id(20)}",
        "from": CONTACT,
        "fromMe": False,
        "participant": CONTACT,
        "to": ME,
        "timestamp": ts_s + 0.853,  # float seconds (research §4.4)
        "reaction": {"text": text, "messageId": f"true_{CONTACT}_{raw_id(10)}"},
    }


def ack(group):
    if group:
        return {
            "id": f"true_{GROUP}_{raw_id(11)}_{GROUP_SENDER}",
            "from": GROUP,
            "to": ME,
            "participant": GROUP_SENDER,
            "fromMe": True,
            "ack": 3,
            "ackName": "READ",
            "_data": {},
        }
    return {
        "id": f"true_{CONTACT}_{raw_id(10)}",
        "from": CONTACT,
        "to": ME,
        "participant": None,
        "fromMe": True,
        "ack": 3,
        "ackName": "READ",
        "_data": {},
    }


TIMELOCK = {"enforcementType": "RESTRICT_ALL_COMPANIONS", "isActive": True,
            "timeEnforcementEnds": 1784477333}
CAPPING = {"cappingStatus": "FIRST_WARNING", "totalQuota": 1000, "usedQuota": 640,
           "cycleStart": 1782874800, "cycleEnd": 1785553199,
           "mvStatus": "NOT_ELIGIBLE", "oteStatus": "NOT_ELIGIBLE"}
PASSKEY = {"challenge": "9WVUYm9AsQ", "timeout": 60000, "rpId": "web.whatsapp.com",
           "allowCredentials": [{"id": "AX8bTgH2", "type": "public-key",
                                 "transports": ["internal", "hybrid"]}],
           "userVerification": "required", "extensions": {}}


def status_cases(engine):
    """(case, status, data, me, source) for session.status (R2)."""
    working = dict(ME_INFO)
    locked = dict(ME_INFO, reachoutTimelock=TIMELOCK)
    capped = dict(ME_INFO, messageCapping=CAPPING)
    cases = [
        ("stopped", "STOPPED", None, None, f"{RECEIVING} §4.1"),
        ("starting", "STARTING", None, None, f"{RECEIVING} §4.1"),
        ("scan-qr-code", "SCAN_QR_CODE", None, None, f"{RECEIVING} §4.1"),
        ("working-me", "WORKING", None, working, f"{RECEIVING} §2, §4.1"),
        ("working-timelock", "WORKING", {"reachoutTimelock": TIMELOCK}, locked,
         f"{RECEIVING} §4.1, {SESSIONS} §4.4"),
        ("working-capping", "WORKING", {"messageCapping": CAPPING}, capped,
         f"{RECEIVING} §4.1, {SESSIONS} §4.5"),
        ("failed", "FAILED", None, None, f"{RECEIVING} §4.1"),
    ]
    if engine == "gows":
        cases += [
            ("passkey-required", "PASSKEY_REQUIRED", PASSKEY, None, f"{SESSIONS} §4.8"),
            ("passkey-confirmation-required", "PASSKEY_CONFIRMATION_REQUIRED",
             {"code": "1234"}, None, f"{SESSIONS} §4.8"),
            ("failed-temporary-ban", "FAILED",
             {"reason": {"event": "TemporaryBan", "Code": 101,
                         # A duration in ns (24 h), not a point in time (#181).
                         "Expire": 86_400_000_000_000}},
             None, f"{SESSIONS} §4.12"),
        ]
    return cases


def status_payload(status, data, ms):
    previous = {"STOPPED": "WORKING", "STARTING": "STOPPED"}.get(status, "STARTING")
    return {
        "name": "default",
        "status": status,
        "statuses": [
            {"status": "STOPPED", "timestamp": ms - 2000},
            {"status": previous, "timestamp": ms - 1000},
            {"status": status, "timestamp": ms},
        ],
        "data": data,
    }


def all_fixtures():
    """(engine, event, case, envelope, source), in a fixed order."""
    out = []
    n = 0

    def any_envelope(engine, event, payload, me, case):
        nonlocal n
        n += 1
        ms = START_MS + n * 1000
        return {
            "id": "evt_" + ulid(ms, f"{engine}/{event}/{case}"),
            "timestamp": ms,
            "event": event,
            "session": "default",
            "metadata": METADATA,
            "me": me,
            "payload": payload(ms),
            "engine": engine.upper(),
            "environment": environment(engine),
        }

    def add_messages(engine, cases):
        for case, payload, source in cases:
            def build(ms, payload=payload):
                built = json.loads(json.dumps(payload))
                built["timestamp"] = ms // 1000
                return built
            out.append((engine, "message.any", case,
                        any_envelope(engine, "message.any", build, ME_INFO, case), source))

    for engine in ENGINES:
        def envelope(event, payload, me, case, engine=engine):
            return any_envelope(engine, event, payload, me, case)

        add_messages(engine, message_cases(0))
        for case, text in (("add", "🙏"), ("remove", "")):
            out.append((engine, "message.reaction", case,
                        envelope("message.reaction", lambda ms, t=text: reaction(ms // 1000, t),
                                 ME_INFO, case),
                        f"{RECEIVING} §4.4"))
        out.append((engine, "message.ack", "read",
                    envelope("message.ack", lambda ms: ack(False), ME_INFO, "read"),
                    f"{RECEIVING} §4.3"))
        out.append((engine, "message.ack.group", "read",
                    envelope("message.ack.group", lambda ms: ack(True), ME_INFO, "read"),
                    f"{RECEIVING} §4.3 (group form)"))
        for case, status, data, me, source in status_cases(engine):
            out.append((engine, "session.status", case,
                        envelope("session.status",
                                 lambda ms, s=status, d=data: status_payload(s, d, ms),
                                 me, case),
                        source))
    # Added later (spec M3-04): after every other fixture, so those keep their
    # ids and times.
    for engine in ENGINES:
        add_messages(engine, more_message_cases(0))
    return out


def write(path, text):
    # newline="\n": the same bytes on every OS, Windows included.
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def main():
    rows = []
    for engine, event, case, envelope, source in all_fixtures():
        path = HERE / engine / event / f"{case}.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        write(path, json.dumps(envelope, ensure_ascii=False, indent=2) + "\n")
        rows.append(f"| `{engine}/{event}/{case}.json` | {source}; synthetic | {VERSION} |")
    manifest = "\n".join([
        "# Event fixtures",
        "",
        "WAHA event envelopes per engine, at `<engine>/<event>/<case>.json` (spec P0-08).",
        "Regenerate with `python3 tools/fixtures/events/make_synthetic.py`.",
        "",
        "All files are **synthetic**: built from the examples quoted in `docs/research/`,",
        "with `engine` and `environment` set per folder. Engine-specific `_data` is",
        "**not yet recorded from real traffic** and is always `{}`; real recordings",
        "replace these files in #42. Ids follow the docs' style (`11111111111@c.us`).",
        "",
        "| Fixture | Source | WAHA version |",
        "|---|---|---|",
        *rows,
        "",
    ])
    write(HERE / "MANIFEST.md", manifest)
    print(f"wrote {len(rows)} fixtures and MANIFEST.md")


if __name__ == "__main__":
    main()
