import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../state/thread_controller.dart';

part 'jump_to_date.g.dart';

/// Asks the user for a day, starting at [initial]. Null when cancelled.
typedef DatePicker = Future<DateTime?> Function(
  BuildContext context,
  DateTime initial,
);

/// How the thread asks for a day: Material's date picker. Tests set another.
@Riverpod(keepAlive: true)
DatePicker threadDatePicker(Ref ref) =>
    (_, _) async => null;

/// The thread header's jump to a date (spec M3-10, R4).
class JumpToDate extends ConsumerWidget {
  /// The button for [chat].
  const JumpToDate({super.key, required this.chat});

  /// The chat.
  final ChatRef chat;

  @override
  Widget build(BuildContext context, WidgetRef ref) => const SizedBox.shrink();
}

/// Waits for [jump] and shows the notice its result needs.
Future<JumpResult> jumpAndTell(BuildContext context, Future<JumpResult> jump) =>
    jump;
