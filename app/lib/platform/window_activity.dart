/// The window's focus and the user's input, told to the core for its
/// presence policy (spec M3-19, R1).
library;

import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../core/bridge/core_api.dart';
import '../core/bridge/core_providers.dart';

part 'window_activity.g.dart';

/// The core hears about the user's input at most once in this time (R1).
const Duration kUserInputInterval = Duration(seconds: 5);

/// Tells the core about the window's focus, and about the user's input.
class WindowActivity {
  /// Tells [core]. [elapsed] is a clock that only goes forward.
  WindowActivity(CoreApi core, {Duration Function()? elapsed});

  /// The window got ([focused] true) or lost the keyboard focus.
  void focusChanged(bool focused) {}

  /// The user typed, clicked or scrolled.
  void userInput() {}
}

/// The app's [WindowActivity], on the core it talks to.
@Riverpod(keepAlive: true)
WindowActivity windowActivity(Ref ref) =>
    WindowActivity(ref.watch(coreApiProvider));

/// Calls [onInput] when the user clicks, scrolls or types below it.
class UserInputListener extends StatelessWidget {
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
  Widget build(BuildContext context) => child;
}
