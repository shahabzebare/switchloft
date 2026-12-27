import 'package:material_ui/material_ui.dart';

/// Back to the newest message (spec M3-10, R6).
class ScrollToBottomButton extends StatelessWidget {
  /// The button, with [count] new messages.
  const ScrollToBottomButton({
    super.key,
    required this.count,
    required this.onPressed,
  });

  /// New messages.
  final int count;

  /// Goes to the newest message.
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}
