@Tags(['golden'])
@TestOn('linux')
library;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/thread/state/thread_clock.dart';
import 'package:switchloft/features/thread/ui/thread_view.dart';

import 'golden_harness.dart';

// The thread's date separators (spec M3-10, R3, AC4): today, yesterday, a
// weekday of this week and an older date, between English and Arabic
// messages both ways, in {light, dark} × {LTR, RTL}. Made and compared on
// Linux only: CI's Linux job compares them, and CI's manual run with
// update_goldens makes them.

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

int _at(int month, int day, int hour, int minute) =>
    DateTime(2026, month, day, hour, minute).millisecondsSinceEpoch ~/ 1000;

MessageDto _message(int pk, int ts, String body, {bool fromMe = false}) =>
    fakeMessage(
      pk: pk,
      ts: ts,
      body: body,
      fromMe: fromMe,
      chatId: _chat.chatId,
      ack: fromMe ? AckDto.read : null,
    );

final _history = [
  _message(1, _at(11, 30, 9, 12), 'Did the invoice go out?'),
  _message(2, _at(11, 30, 9, 20), 'Yes, this morning', fromMe: true),
  _message(3, _at(12, 22, 18, 5), 'صباح الخير، هل وصلك الملف؟'),
  _message(4, _at(12, 22, 18, 7), 'نعم، شكرًا', fromMe: true),
  _message(5, _at(12, 24, 21, 40), 'See you at ten tomorrow'),
  _message(6, _at(12, 25, 8, 3), 'On my way', fromMe: true),
  _message(7, _at(12, 25, 8, 15), 'أنا عند الباب'),
];

void main() {
  goldenMatrix(
    'thread_date_separators',
    (_) => ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(
          FakeCoreApi(history: {_chat: _history}),
        ),
        threadClockProvider.overrideWithValue(() => _now),
      ],
      child: const ThreadView(chat: _chat),
    ),
    size: const Size(600, 640),
  );
}
