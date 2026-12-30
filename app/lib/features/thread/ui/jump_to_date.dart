import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../state/thread_controller.dart';

part 'jump_to_date.g.dart';

/// How long a jump's notice shows.
const Duration kJumpNotice = Duration(seconds: 3);

/// Asks the user for a day, starting at [initial]. Null when cancelled.
typedef DatePicker = Future<DateTime?> Function(
  BuildContext context,
  DateTime initial,
);

/// Material's date picker, from 2009 (WhatsApp's first year) to the end of
/// next year.
Future<DateTime?> pickDateWithMaterial(BuildContext context, DateTime initial) {
  final first = DateTime(2009);
  final last = DateTime(DateTime.now().year + 1, 12, 31);
  return showDatePicker(
    context: context,
    initialDate: initial.isBefore(first)
        ? first
        : (initial.isAfter(last) ? last : initial),
    firstDate: first,
    lastDate: last,
  );
}

/// How the thread asks for a day: [pickDateWithMaterial]. Tests set another.
@Riverpod(keepAlive: true)
DatePicker threadDatePicker(Ref ref) => pickDateWithMaterial;

/// Waits for [jump] and shows the notice its result needs (spec M3-10, R4,
/// R5): none for a jump that went or was taken over, "no messages from
/// [day] or later", "that message isn't on this computer", or that it
/// failed. #74 calls it with `jumpToMessage` when a quote is tapped.
Future<JumpResult> jumpAndTell(
  BuildContext context,
  Future<JumpResult> jump, {
  DateTime? day,
}) async {
  final messenger = ScaffoldMessenger.maybeOf(context);
  final l10n = context.l10n;
  final locale = Localizations.localeOf(context).toLanguageTag();
  final result = await jump;
  final text = switch (result) {
    JumpResult.jumped || JumpResult.cancelled => null,
    JumpResult.noneThatNew => l10n.threadNoMessagesFrom(
      DateFormat.yMMMd(locale).format(day ?? DateTime.now()),
    ),
    JumpResult.notCached => l10n.threadNotCached,
    JumpResult.failed => l10n.threadJumpFailed,
  };
  if (text != null) {
    messenger?.showSnackBar(
      SnackBar(
        key: const ValueKey('thread-notice'),
        content: Text(text),
        duration: kJumpNotice,
      ),
    );
  }
  return result;
}

/// The thread header's jump to a date (spec M3-10, R4): a calendar button
/// that asks for a day and jumps to its first message, and an indeterminate
/// progress indicator in its place while the jump looks for it, which can
/// page the chat's history from the server first.
class JumpToDate extends ConsumerWidget {
  /// The button for [chat].
  const JumpToDate({super.key, required this.chat});

  /// The chat.
  final ChatRef chat;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final colors = context.colors;
    final provider = threadControllerProvider(chat);
    final jumping = ref.watch(provider.select((s) => s.jumping));
    if (jumping) {
      return SizedBox.square(
        dimension: 48,
        child: Center(
          child: SizedBox.square(
            dimension: 20,
            child: CircularProgressIndicator(
              key: const ValueKey('jump-progress'),
              strokeWidth: 2,
              color: colors.accent,
              semanticsLabel: l10n.threadJumping,
            ),
          ),
        ),
      );
    }
    return IconButton(
      key: const ValueKey('jump-to-date'),
      tooltip: l10n.threadJumpToDate,
      icon: Icon(Icons.event_outlined, color: colors.ink2),
      onPressed: () async {
        final pick = ref.read(threadDatePickerProvider);
        final controller = ref.read(provider.notifier);
        final day = await pick(context, DateTime.now());
        if (day == null || !context.mounted) return;
        unawaited(jumpAndTell(context, controller.jumpToDate(day), day: day));
      },
    );
  }
}
