// The window's focus and the user's input reach the core, for its presence
// policy (spec M3-19, R1): every focus and blur, and input at most once
// every 5 s while the user types, clicks or scrolls.
import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/platform/window_activity.dart';
import 'package:window_manager/window_manager.dart';

import '../support/switchloft_app.dart';

/// A clock that moves only when a test says so.
class _Clock {
  Duration now = Duration.zero;

  Duration call() => now;
}

/// A native window for a test: it says whether it has the focus, and keeps
/// its listeners so a test can send them events.
class _FakeWindow implements Window {
  _FakeWindow({required this.isFocused});

  @override
  final bool isFocused;

  /// The listeners, by their ids.
  final Map<ListenerId, FutureOr<void> Function(WindowEvent)> listeners = {};

  ListenerId _lastId = 0;

  @override
  ListenerId addListener(FutureOr<void> Function(WindowEvent) callback) {
    listeners[++_lastId] = callback;
    return _lastId;
  }

  @override
  bool removeListener(ListenerId listenerId) =>
      listeners.remove(listenerId) != null;

  /// Sends [event] to every listener.
  void emit(WindowEvent event) {
    for (final listener in [...listeners.values]) {
      unawaited(Future.sync(() => listener(event)));
    }
  }

  @override
  Object? noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

void main() {
  test('every focus and blur goes to the core, in order', () async {
    final core = FakeCoreApi();
    final activity = WindowActivity(core);
    activity
      ..focusChanged(true)
      ..focusChanged(false)
      ..focusChanged(true);
    await pumpEventQueue();
    expect(core.windowFocus, [true, false, true]);
  });

  test('the app knows whether the window has the focus: it has until told '
      'otherwise, as the core assumes (spec M3-18)', () {
    final activity = WindowActivity(FakeCoreApi());
    final heard = <bool>[];
    activity.focused.addListener(() => heard.add(activity.focused.value));
    expect(activity.focused.value, isTrue);
    activity
      ..focusChanged(false)
      ..focusChanged(false)
      ..focusChanged(true);
    expect(heard, [false, true]);
    expect(activity.focused.value, isTrue);
  });

  test('input goes to the core at most once every 5 s', () async {
    final core = FakeCoreApi();
    final clock = _Clock();
    final activity = WindowActivity(core, elapsed: clock.call);
    expect(kUserInputInterval, const Duration(seconds: 5));

    activity.userInput();
    clock.now = const Duration(seconds: 1);
    activity.userInput();
    clock.now = const Duration(milliseconds: 4999);
    activity.userInput();
    await pumpEventQueue();
    expect(core.userInputs, 1, reason: 'within 5 s of the first');

    clock.now = const Duration(seconds: 5);
    activity.userInput();
    clock.now = const Duration(seconds: 9);
    activity.userInput();
    await pumpEventQueue();
    expect(core.userInputs, 2, reason: 'the 5 s count from the last one sent');

    clock.now = const Duration(seconds: 10);
    activity.userInput();
    await pumpEventQueue();
    expect(core.userInputs, 3);
  });

  test('a core that fails is not an error of the app', () async {
    final core = FakeCoreApi();
    final activity = WindowActivity(core);
    core.nextWindowError = const BridgeError(
      code: ErrorCode.notInitialized,
      message: 'init has not finished yet',
    );
    activity.focusChanged(false);
    await pumpEventQueue();
    core.nextWindowError = const BridgeError(
      code: ErrorCode.notInitialized,
      message: 'init has not finished yet',
    );
    activity.userInput();
    await pumpEventQueue();
    expect(core.windowFocus, isEmpty);
    expect(core.userInputs, 0);
  });

  test('watchWindowFocus tells the focus now, then each focus and blur, '
      'until it is stopped; then its listener is gone', () async {
    final core = FakeCoreApi();
    final window = _FakeWindow(isFocused: false);
    final stop = watchWindowFocus(WindowActivity(core), window: window);
    window
      ..emit(const WindowFocusedEvent(windowId: 1))
      ..emit(const WindowBlurredEvent(windowId: 1));
    await pumpEventQueue();
    expect(core.windowFocus, [false, true, false]);

    stop();
    expect(window.listeners, isEmpty);
    window.emit(const WindowFocusedEvent(windowId: 1));
    await pumpEventQueue();
    expect(core.windowFocus, [false, true, false]);
  });

  group('UserInputListener', () {
    Future<List<String>> pumpListener(WidgetTester tester) async {
      final inputs = <String>[];
      await tester.pumpWidget(
        UserInputListener(
          onInput: () => inputs.add('input'),
          child: const Directionality(
            textDirection: TextDirection.ltr,
            child: SizedBox.expand(),
          ),
        ),
      );
      return inputs;
    }

    testWidgets('a click is input', (tester) async {
      final inputs = await pumpListener(tester);
      await tester.tapAt(const Offset(10, 10));
      expect(inputs, hasLength(1));
    });

    testWidgets('a mouse wheel and a trackpad scroll are input', (
      tester,
    ) async {
      final inputs = await pumpListener(tester);
      final mouse = TestPointer(1, PointerDeviceKind.mouse);
      await tester.sendEventToBinding(mouse.hover(const Offset(10, 10)));
      await tester.sendEventToBinding(mouse.scroll(const Offset(0, 40)));
      expect(inputs, hasLength(1));

      final trackpad = TestPointer(2, PointerDeviceKind.trackpad);
      await tester.sendEventToBinding(
        trackpad.panZoomStart(const Offset(10, 10)),
      );
      expect(inputs, hasLength(2));
    });

    testWidgets('a key press is input, its release is not', (tester) async {
      final inputs = await pumpListener(tester);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.keyA);
      expect(inputs, hasLength(1));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.keyA);
      expect(inputs, hasLength(1));
    });

    testWidgets('once it is gone, keys are not input', (tester) async {
      final inputs = await pumpListener(tester);
      await tester.pumpWidget(const SizedBox());
      await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
      expect(inputs, isEmpty);
    });
  });

  testWidgets('in the app, a click reaches the core as input', (tester) async {
    final core = FakeCoreApi();
    await pumpSwitchloft(tester, core: core);
    await tester.tapAt(const Offset(600, 400));
    await tester.pump();
    expect(core.userInputs, 1);
  });
}
