import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../settings/state/privacy.dart';
import '../data/thread_repository.dart';

/// How long the thread menu's notice shows.
const Duration kThreadMenuNotice = Duration(seconds: 3);

/// What the thread menu offers.
enum _ThreadMenuItem {
  /// Tell WhatsApp once that the chat was read (spec M3-18, R4).
  markReadOnPhone,
}

/// The thread header's menu (spec M3-18, R4): a button with three dots that
/// opens it. While "Send read receipts" is off, it offers "Mark as read on
/// phone", which has the core tell WhatsApp once that [chat] was read,
/// whatever the setting says. While the setting is on, the menu has nothing
/// to offer, and doesn't show. The button takes the keyboard focus like the
/// header's others; its tooltip is its name for screen readers.
class ThreadHeaderMenu extends ConsumerWidget {
  /// The menu of [chat]'s thread.
  const ThreadHeaderMenu({super.key, required this.chat});

  /// The chat.
  final ChatRef chat;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final sends = ref.watch(
      privacySettingsProvider.select((p) => p.sendReadReceipts),
    );
    if (sends) return const SizedBox.shrink();
    final l10n = context.l10n;
    final colors = context.colors;
    return PopupMenuButton<_ThreadMenuItem>(
      key: const ValueKey('thread-menu'),
      tooltip: l10n.threadMenu,
      icon: Icon(Icons.more_vert, color: colors.ink2),
      onSelected: (item) => switch (item) {
        _ThreadMenuItem.markReadOnPhone => _markReadOnPhone(context, ref),
      },
      itemBuilder: (context) => [
        PopupMenuItem(
          key: const ValueKey('mark-read-on-phone'),
          value: _ThreadMenuItem.markReadOnPhone,
          child: Text(l10n.threadMarkReadOnPhone),
        ),
      ],
    );
  }

  /// Asks the core for the read, and says so when it didn't go: it failed,
  /// or the chat's session isn't working.
  Future<void> _markReadOnPhone(BuildContext context, WidgetRef ref) async {
    final messenger = ScaffoldMessenger.maybeOf(context);
    final failed = context.l10n.threadMarkReadOnPhoneFailed;
    bool went;
    try {
      went = await ref.read(threadRepositoryProvider).markReadOnPhone(chat);
    } on Object catch (error) {
      // Its type only: the text can hold a phone number.
      debugPrint(
        'Switchloft: the chat was not marked read on the phone: '
        '${error.runtimeType}',
      );
      went = false;
    }
    if (went) return;
    messenger?.showSnackBar(
      SnackBar(
        key: const ValueKey('thread-menu-notice'),
        content: Text(failed),
        duration: kThreadMenuNotice,
      ),
    );
  }
}
