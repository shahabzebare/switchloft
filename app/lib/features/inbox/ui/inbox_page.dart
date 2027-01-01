import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import '../../groups/ui/group_drawer.dart';
import '../state/inbox_controller.dart';
import 'chat_list_pane.dart';
import 'thread_area.dart';

/// The Inbox screen (spec M3-09, R1; plan §5.3): the chat list of every
/// session, the thread area (#73) and the details drawer, side by side from
/// the start of the window. The drawer of a group shows its details (spec
/// M3-22); Ctrl+I, or Cmd+I on macOS, opens and closes it.
class InboxPage extends ConsumerStatefulWidget {
  /// The screen.
  const InboxPage({super.key});

  @override
  ConsumerState<InboxPage> createState() => _InboxPageState();
}

class _InboxPageState extends ConsumerState<InboxPage> {
  /// Whether the details drawer is open. View state only.
  bool _drawerOpen = false;

  void _toggleDrawer() => setState(() => _drawerOpen = !_drawerOpen);

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final divider = BorderSide(color: colors.line);
    final mac = defaultTargetPlatform == TargetPlatform.macOS;
    return Shortcuts(
      shortcuts: {
        SingleActivator(LogicalKeyboardKey.keyI, meta: mac, control: !mac):
            const _ToggleDetailsIntent(),
      },
      child: Actions(
        actions: {
          _ToggleDetailsIntent: CallbackAction<_ToggleDetailsIntent>(
            onInvoke: (_) => _toggleDrawer(),
          ),
        },
        // The page holds the focus while nothing in it does, so the
        // shortcut works from anywhere on it.
        child: Focus(
          autofocus: true,
          skipTraversal: true,
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              DecoratedBox(
                decoration: BoxDecoration(
                  border: BorderDirectional(end: divider),
                ),
                child: const SizedBox(
                  key: ValueKey('chat-list-pane'),
                  width: SwitchloftSizes.chatListPane,
                  child: ChatListPane(),
                ),
              ),
              Expanded(
                child: ThreadArea(
                  drawerOpen: _drawerOpen,
                  onToggleDrawer: _toggleDrawer,
                ),
              ),
              if (_drawerOpen)
                DecoratedBox(
                  key: const ValueKey('details-drawer'),
                  decoration: BoxDecoration(
                    color: colors.surface,
                    border: BorderDirectional(start: divider),
                  ),
                  child: const SizedBox(
                    width: SwitchloftSizes.detailsDrawer,
                    child: _Details(),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Opens or closes the details drawer.
class _ToggleDetailsIntent extends Intent {
  const _ToggleDetailsIntent();
}

/// What the drawer shows: the open group's details (spec M3-22). A direct
/// chat's details come with #115.
class _Details extends ConsumerWidget {
  const _Details();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final open = ref.watch(inboxControllerProvider.select((s) => s.open));
    if (open == null || !open.chatId.endsWith('@g.us')) {
      return const SizedBox.shrink();
    }
    final row = ref.watch(inboxControllerProvider.select((s) => s.peek(open)));
    return GroupDrawer(
      // A new drawer for each group: its search and list start afresh.
      key: ValueKey<(String, ChatRef)>(('group-drawer', open)),
      chat: open,
      avatarPath: row?.avatarPath,
      sessionColor: row?.sessionColor,
      onOpenChat: ref.read(inboxControllerProvider.notifier).open,
    );
  }
}
