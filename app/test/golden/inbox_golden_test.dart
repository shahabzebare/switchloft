@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/features/inbox/state/inbox_banner.dart';
import 'package:switchloft/features/inbox/state/inbox_clock.dart';
import 'package:switchloft/features/inbox/ui/chat_list_pane.dart';

import 'golden_harness.dart';

// The chat list pane (spec M3-09, AC1): a row of every preview kind, both
// badges, three session colors and a stand-in in the banner slot (#55 isn't
// built), in {light, dark} × {LTR, RTL}. Made and compared on Linux only:
// CI's Linux job compares them, and CI's manual run with update_goldens
// makes them.

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

int _at(int day, int hour, int minute) =>
    DateTime(2026, 12, day, hour, minute).millisecondsSinceEpoch ~/ 1000;

PreviewDto _preview(
  MessageKindDto kind, {
  String? text,
  bool fromMe = false,
  String? sender,
  bool revoked = false,
}) => PreviewDto(
  kind: kind,
  text: text,
  fromMe: fromMe,
  senderName: sender,
  ack: fromMe ? AckDto.read : null,
  revoked: revoked,
);

/// One chat of every preview kind, newest first, across three sessions.
final _chats = [
  fakeChat(
    pk: 13,
    kind: ChatKindDto.group,
    displayName: 'Switchloft Team',
    lastTs: _at(25, 15, 12),
    preview: _preview(
      MessageKindDto.text,
      text: 'Lunch after the demo?',
      sender: 'Alex Rivera',
    ),
    unread: 4,
    unreadMentions: 1,
  ),
  fakeChat(
    pk: 12,
    displayName: 'ليلى حسن',
    session: 'home',
    sessionColor: 2,
    lastTs: _at(25, 9, 5),
    preview: _preview(MessageKindDto.voice),
    unread: 2,
  ),
  fakeChat(
    pk: 11,
    displayName: 'Sam Carter',
    session: 'shop',
    sessionColor: 4,
    lastTs: _at(25, 8, 40),
    preview: _preview(
      MessageKindDto.image,
      text: 'The new shelves',
      fromMe: true,
    ),
  ),
  fakeChat(
    pk: 10,
    displayName: '+1 555 000 1010',
    lastTs: _at(24, 22, 10),
    preview: _preview(MessageKindDto.video),
    muted: true,
    unread: 12,
  ),
  fakeChat(
    pk: 9,
    displayName: 'Noor',
    session: 'home',
    sessionColor: 2,
    lastTs: _at(24, 18, 0),
    preview: _preview(MessageKindDto.audio),
  ),
  fakeChat(
    pk: 8,
    displayName: 'Invoices',
    session: 'shop',
    sessionColor: 4,
    lastTs: _at(23, 11, 30),
    preview: _preview(MessageKindDto.document, text: 'invoice-0042.pdf'),
  ),
  fakeChat(
    pk: 7,
    displayName: 'Maya',
    lastTs: _at(22, 19, 45),
    preview: _preview(MessageKindDto.sticker, fromMe: true),
  ),
  fakeChat(
    pk: 6,
    displayName: 'Omar',
    session: 'home',
    sessionColor: 2,
    lastTs: _at(21, 13, 0),
    preview: _preview(MessageKindDto.location),
  ),
  fakeChat(
    pk: 5,
    displayName: 'Front desk',
    session: 'shop',
    sessionColor: 4,
    lastTs: _at(20, 10, 15),
    preview: _preview(MessageKindDto.vCard),
  ),
  fakeChat(
    pk: 4,
    kind: ChatKindDto.group,
    displayName: 'Family',
    session: 'home',
    sessionColor: 2,
    lastTs: _at(19, 9, 0),
    preview: _preview(
      MessageKindDto.poll,
      text: 'Dinner on Sunday?',
      sender: 'Mum',
    ),
  ),
  fakeChat(
    pk: 3,
    kind: ChatKindDto.group,
    displayName: 'Suppliers',
    session: 'shop',
    sessionColor: 4,
    lastTs: _at(15, 16, 20),
    preview: _preview(MessageKindDto.system),
  ),
  fakeChat(
    pk: 2,
    displayName: 'Lee',
    lastTs: _at(10, 12, 0),
    preview: _preview(MessageKindDto.unknown),
  ),
  fakeChat(
    pk: 1,
    displayName: 'Chris',
    lastTs: _at(1, 8, 0),
    preview: _preview(MessageKindDto.text, text: 'secret', revoked: true),
  ),
];

/// A stand-in for #55's restriction banner, in the slot.
Widget? _standIn(BuildContext context, List<SessionRef> sessions) => Container(
  key: const ValueKey('stand-in-banner'),
  color: context.colors.warnSoft,
  padding: const EdgeInsetsDirectional.symmetric(horizontal: 12, vertical: 8),
  child: Text(
    'Stand-in banner: ${sessions.length} sessions',
    style: TextStyle(color: context.colors.warn),
  ),
);

void main() {
  goldenMatrix(
    'inbox_list',
    (_) => ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(
          FakeCoreApi(
            chats: _chats,
            sessions: [
              fakeSession(),
              fakeSession(name: 'home', color: 2),
              fakeSession(name: 'shop', color: 4),
            ],
          ),
        ),
        inboxClockProvider.overrideWithValue(() => _now),
        inboxBannerProvider.overrideWithValue(_standIn),
      ],
      child: const ChatListPane(),
    ),
    size: Size(
      SwitchloftSizes.chatListPane,
      // Room for the chips on two lines, as Arabic needs.
      SwitchloftSizes.chatRow * _chats.length + 220,
    ),
  );
}
