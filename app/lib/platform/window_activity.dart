/// The window's focus and the user's input, told to the core for its
/// presence policy (spec M3-19, R1). After a minute without either, the
/// core tells WhatsApp that the account is offline, so the user's phone
/// keeps getting notifications while Switchloft is open but not in use.
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';
import 'package:window_manager/window_manager.dart';

import '../core/bridge/core_api.dart';
import '../core/bridge/core_providers.dart';

part 'window_activity.g.dart';

/// The core hears about the user's input at most once in this time (R1).
const Duration kUserInputInterval = Duration(seconds: 5);

/// Tells the core about every focus and blur of the window, and about the
/// user's input at most once every [kUserInputInterval].
///
/// What the core answers doesn't matter to the user: a call that fails is
/// written to the debug log and forgotten.
class WindowActivity {
  /// Tells [core]. [elapsed] is a clock that only goes forward; by default
  /// a stopwatch that starts now.
  WindowActivity(this._core, {Duration Function()? elapsed})
    : _elapsed = elapsed ?? _stopwatch();

  final CoreApi _core;
  final Duration Function() _elapsed;

  /// When input was last told to the core.
  Duration? _lastInput;

  /// Whether the window has the keyboard focus, as last told: focused until
  /// told otherwise, as the core assumes. The thread marks its chat read
  /// only while it is (spec M3-18, R2, R3).
  ValueListenable<bool> get focused => _focused;
  final ValueNotifier<bool> _focused = ValueNotifier(true);

  static Duration Function() _stopwatch() {
    final stopwatch = Stopwatch()..start();
    return () => stopwatch.elapsed;
  }

  /// The window got ([focused] true) or lost the keyboard focus.
  void focusChanged(bool focused) {
    unawaited(_tell(() => _core.setWindowFocus(focused)));
    _focused.value = focused;
  }

  /// The user typed, clicked or scrolled. The core hears about it unless it
  /// heard about input less than [kUserInputInterval] ago.
  void userInput() {
    final now = _elapsed();
    final last = _lastInput;
    if (last != null && now - last < kUserInputInterval) return;
    _lastInput = now;
    unawaited(_tell(_core.noteUserInput));
  }

  Future<void> _tell(Future<void> Function() call) async {
    try {
      await call();
    } on Object catch (error) {
      // Says nothing private: no message, no number, no key.
      debugPrint('Switchloft: the window activity was not told: $error');
    }
  }
}

/// The app's [WindowActivity], on the core it talks to.
@Riverpod(keepAlive: true)
WindowActivity windowActivity(Ref ref) =>
    WindowActivity(ref.watch(coreApiProvider));

/// Calls [onInput] when the user clicks, scrolls (a mouse wheel or a
/// trackpad) or presses a key while it is in the tree.
class UserInputListener extends StatefulWidget {
  /// A listener around [child].
  const UserInputListener({
    super.key,
    required this.onInput,
    required this.child,
  });

  /// Called for each click, scroll and key press.
  final VoidCallback onInput;

  /// What it listens to.
  final Widget child;

  @override
  State<UserInputListener> createState() => _UserInputListenerState();
}

class _UserInputListenerState extends State<UserInputListener> {
  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    super.dispose();
  }

  /// A key going down, or repeating, is input. The key is never handled
  /// here, so the app still gets it.
  bool _onKey(KeyEvent event) {
    if (event is KeyDownEvent || event is KeyRepeatEvent) widget.onInput();
    return false;
  }

  void _onPointerSignal(PointerSignalEvent event) {
    if (event is PointerScrollEvent) widget.onInput();
  }

  @override
  Widget build(BuildContext context) => Listener(
    behavior: HitTestBehavior.translucent,
    onPointerDown: (_) => widget.onInput(),
    onPointerSignal: _onPointerSignal,
    onPointerPanZoomStart: (_) => widget.onInput(),
    child: widget.child,
  );
}

/// Tells [activity] whether the native window has the focus now, then on
/// every focus and blur, until the returned function is called. Call it once
/// from `main`, after `initWindow`. [window] is the app's own window unless
/// a test gives one. It does nothing when there is no native window.
VoidCallback watchWindowFocus(WindowActivity activity, {Window? window}) {
  final watched = window ?? WindowManager.instance.getCurrent();
  if (watched == null) return () {};
  activity.focusChanged(watched.isFocused);
  final listener = watched.addListener((event) {
    if (event is WindowFocusedEvent) {
      activity.focusChanged(true);
    } else if (event is WindowBlurredEvent) {
      activity.focusChanged(false);
    }
  });
  return () => watched.removeListener(listener);
}
