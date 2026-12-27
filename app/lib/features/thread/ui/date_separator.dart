import 'package:material_ui/material_ui.dart';

/// A day's label between messages (spec M3-10, R3).
class DateSeparator extends StatelessWidget {
  /// The separator of [day].
  const DateSeparator({super.key, required this.day, required this.now});

  /// The local day.
  final DateTime day;

  /// The time now.
  final DateTime now;

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}
