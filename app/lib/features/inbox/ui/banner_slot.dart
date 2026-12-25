import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../state/inbox_banner.dart';
import '../state/inbox_controller.dart';
import '../state/inbox_filter.dart';
import '../state/inbox_sessions.dart';

/// The slot above the chat list for the restriction banner of #55 (spec
/// M3-09, R7). It hands the banner the sessions in the current filter:
/// the ones picked, or every session when none is. Until #55 it shows
/// nothing: see `inboxBannerProvider`.
class InboxBannerSlot extends ConsumerWidget {
  /// The slot.
  const InboxBannerSlot({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final picked = ref.watch(
      inboxControllerProvider.select((s) => s.filter.sessions),
    );
    final List<SessionRef> sessions;
    if (picked.isEmpty) {
      sessions = [
        for (final session in ref.watch(inboxSessionsProvider))
          SessionRef(serverId: session.serverId, name: session.name),
      ];
    } else {
      sessions = [...picked]..sort(compareSessions);
    }
    final banner = ref.watch(inboxBannerProvider)(context, sessions);
    return SizedBox(
      key: const ValueKey('inbox-banner'),
      width: double.infinity,
      child: banner,
    );
  }
}
