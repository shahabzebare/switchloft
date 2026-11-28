import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show Int64List;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/src/rust/api.dart';

UiEventBatch batch(int i) =>
    UiEventBatch(seq: i, ticks: Int64List.fromList([i]));

String textOf(WidgetTester tester, String key) =>
    tester.widget<Text>(find.byKey(ValueKey<String>(key))).data ?? '';

void main() {
  testWidgets('shows the live tick count and batches per second (R8)', (
    tester,
  ) async {
    final events = StreamController<UiEventBatch>();
    // Don't await close(): with no listener its future never completes.
    addTearDown(() => unawaited(events.close()));
    await tester.pumpWidget(SwitchloftApp(events: events.stream));

    for (var i = 1; i <= 60; i++) {
      events.add(batch(i));
    }
    await tester.pump();
    expect(textOf(tester, 'ticks'), 'Tick 60');

    await tester.pump(const Duration(seconds: 1));
    expect(textOf(tester, 'rate'), '60 batches/s');

    for (var i = 61; i <= 90; i++) {
      events.add(batch(i));
    }
    await tester.pump(const Duration(seconds: 1));
    expect(textOf(tester, 'ticks'), 'Tick 90');
    expect(textOf(tester, 'rate'), '30 batches/s');
  });

  testWidgets('shows a bridge error instead of crashing (R6)', (tester) async {
    final events = StreamController<UiEventBatch>();
    // Don't await close(): with no listener its future never completes.
    addTearDown(() => unawaited(events.close()));
    await tester.pumpWidget(SwitchloftApp(events: events.stream));

    events.addError(BridgeError.notInitialized);
    await tester.pump();
    expect(textOf(tester, 'core-error'), 'Core error: notInitialized');
  });

  testWidgets('cancels its subscription when it goes away (R7)', (
    tester,
  ) async {
    var cancelled = false;
    final events = StreamController<UiEventBatch>(
      onCancel: () => cancelled = true,
    );
    // Don't await close(): with no listener its future never completes.
    addTearDown(() => unawaited(events.close()));
    await tester.pumpWidget(SwitchloftApp(events: events.stream));
    await tester.pumpWidget(const SizedBox());
    expect(cancelled, isTrue);
  });
}
