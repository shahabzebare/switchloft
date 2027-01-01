@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/features/thread/ui/bubbles/system_line.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

import 'golden_harness.dart';

// The bubble set (spec M3-11, AC3: R4 to R9, and R12's colors): each state
// of a bubble in {light, dark} × {LTR, RTL}, on the thread's background.
// Made and compared on Linux only: CI's Linux job compares them, and CI's
// manual run with update_goldens makes them. Emoji other than ❤ show as
// boxes: the test renderer has no color emoji font, which draws them in
// the app.

const _sara = PersonDto(id: '15550000002@c.us', displayName: 'Sara');
const _omar = PersonDto(id: '15550000003@c.us', displayName: 'Omar Khalil');
const _layla = PersonDto(id: '15550000004@c.us', displayName: 'ليلى');

const _stored = MsgRef(
  serverId: 'server-1',
  session: 'default',
  msgId: 'false_15550000002@c.us_Q1',
);

/// 09:41 UTC, 30 December 2026.
const _ts = 1798623660;

MessageDto _in(
  int pk,
  String body, {
  PersonDto sender = _sara,
  List<PersonDto> mentions = const [],
  QuotedDto? quoted,
  bool edited = false,
  bool revoked = false,
  List<ReactionDto> reactions = const [],
  MessageKindDto kind = MessageKindDto.text,
}) => fakeMessage(
  pk: pk,
  ts: _ts + pk * 60,
  body: body,
  senderId: sender.id,
  senderName: sender.displayName,
  mentions: mentions,
  quoted: quoted,
  edited: edited,
  revoked: revoked,
  reactions: reactions,
  kind: kind,
);

MessageDto _out(
  int pk,
  String body, {
  AckDto ack = AckDto.read,
  bool failed = false,
  QuotedDto? quoted,
  bool edited = false,
  bool revoked = false,
  List<ReactionDto> reactions = const [],
  MessageKindDto kind = MessageKindDto.text,
}) => fakeMessage(
  pk: pk,
  ts: _ts + pk * 60,
  body: body,
  fromMe: true,
  ack: ack,
  failed: failed,
  quoted: quoted,
  edited: edited,
  revoked: revoked,
  reactions: reactions,
  kind: kind,
);

MessageDto _system(int pk, String action, List<PersonDto> people) =>
    fakeMessage(
      pk: pk,
      ts: _ts + pk * 60,
      body: '',
      kind: MessageKindDto.system,
      system: SystemDto(action: action, participants: people),
    );

/// Text, formatting, links and mentions, from three senders in a group
/// (R1 to R3, R9).
final _text = [
  _in(
    1,
    'Hi @15550000003, the *new* plan is on example.com/plan and '
    'https://docs.example.org: _read it_ before ~Monday~ Tuesday.',
    mentions: const [_omar],
  ),
  _in(
    2,
    'Numbers:\n1. `rent` 1,200\n2. power 90\n> total on the sheet',
    sender: _omar,
  ),
  _in(
    3,
    'مرحبا @15550000002، *الاجتماع* غدًا في www.example.sa',
    sender: _layla,
    mentions: const [_sara],
  ),
  _out(4, 'Got it: ```SELECT * FROM plan```'),
  _out(5, 'سأرسل الملف مساءً https://example.com'),
];

/// Quotes, "Edited", deleted and failed (R4, R5, R8).
final _quotes = [
  _in(
    11,
    'Yes, this one',
    quoted: const QuotedDto(
      msg: _stored,
      senderName: 'Omar Khalil',
      body: 'Which photo should we use for the flyer?',
      kind: MessageKindDto.text,
    ),
  ),
  _out(
    12,
    'Perfect',
    quoted: const QuotedDto(senderName: 'Sara', kind: MessageKindDto.image),
  ),
  _in(
    13,
    'حسنًا',
    sender: _layla,
    quoted: const QuotedDto(
      senderName: 'Sara',
      body: 'Voice notes are fine too',
      kind: MessageKindDto.voice,
    ),
  ),
  _in(14, 'ok', edited: true),
  _out(15, 'k', edited: true),
  _in(16, 'gone', revoked: true),
  _out(17, 'gone', revoked: true),
  _out(18, 'This one did not go', failed: true, ack: AckDto.error),
];

/// Ticks, reactions and system lines (R6 to R8).
final _ticks = [
  _system(21, 'join', const [_sara, _layla]),
  _out(22, 'Sending…', ack: AckDto.pending),
  _out(23, 'On the server', ack: AckDto.server),
  _out(24, 'On their phone', ack: AckDto.device),
  _out(
    25,
    'Read',
    reactions: const [
      ReactionDto(emoji: '👍', count: 2, mine: false, people: [_sara, _omar]),
    ],
  ),
  _out(
    26,
    'A voice note, played',
    ack: AckDto.played,
    kind: MessageKindDto.voice,
  ),
  _in(
    27,
    'Nice',
    reactions: const [
      ReactionDto(emoji: '❤', count: 3, mine: true, people: [_omar, _layla]),
      ReactionDto(emoji: '😂', count: 1, mine: false, people: [_layla]),
    ],
  ),
  _system(28, 'promote', const [_omar]),
  _system(29, 'leave', const [_layla]),
  _system(30, 'subject', const [_sara]),
];

class _Bubbles extends StatelessWidget {
  const _Bubbles(this.messages);

  final List<MessageDto> messages;

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: context.colors.chatBg,
    child: Padding(
      padding: const EdgeInsetsDirectional.symmetric(vertical: 8),
      child: Column(
        children: [
          for (final message in messages)
            if (message.kind == MessageKindDto.system)
              SystemLine(message: message)
            else
              TextBubble(message: message, maxWidth: 380),
        ],
      ),
    ),
  );
}

void main() {
  goldenMatrix(
    'bubbles_text',
    (_) => _Bubbles(_text),
    size: const Size(600, 480),
  );
  goldenMatrix(
    'bubbles_quotes_edits',
    (_) => _Bubbles(_quotes),
    size: const Size(600, 700),
  );
  goldenMatrix(
    'bubbles_ticks_reactions',
    (_) => _Bubbles(_ticks),
    size: const Size(600, 560),
  );
}
