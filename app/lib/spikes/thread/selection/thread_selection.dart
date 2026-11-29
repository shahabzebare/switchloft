import 'package:material_ui/material_ui.dart';

// Spike code (P0-12, #13): how text is selected and copied in the thread.
// The mode is chosen in this one place, so #74 can keep the chosen mode.

/// How the thread's text can be selected (P0-12 R1).
enum SelectionMode {
  /// Mode A: one `SelectionArea` around the whole scroll view, so a drag
  /// can select across bubbles.
  area('Selection across bubbles'),

  /// Mode B: each bubble is selectable on its own, with a Copy action for
  /// the whole message.
  perBubble('Selection per bubble');

  const SelectionMode(this.label);

  /// What the debug toggle says.
  final String label;
}

/// Applies a [SelectionMode] to the thread: around the whole scroll view in
/// mode A, and around each bubble in mode B (see [bubble]).
class ThreadSelection extends InheritedWidget {
  const ThreadSelection({super.key, required this.mode, required super.child});

  final SelectionMode mode;

  /// Wraps one bubble's [child] for the mode of the nearest
  /// [ThreadSelection]. [body] is the message text that Copy copies.
  static Widget bubble(
    BuildContext context, {
    required String body,
    required Widget child,
  }) => child;

  @override
  bool updateShouldNotify(ThreadSelection oldWidget) => mode != oldWidget.mode;
}
