import 'package:material_ui/material_ui.dart';

import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import 'search_panel.dart';
import 'thread_area.dart';

/// The Inbox screen (spec M3-09, R1; plan §5.3): the chat list of every
/// session, the thread area (#73) and the details drawer slot (#85), side
/// by side from the start of the window.
class InboxPage extends StatefulWidget {
  /// The screen.
  const InboxPage({super.key});

  @override
  State<InboxPage> createState() => _InboxPageState();
}

class _InboxPageState extends State<InboxPage> {
  /// Whether the details drawer is open. View state only.
  bool _drawerOpen = false;

  @override
  Widget build(BuildContext context) => SearchShortcuts(child: _panes(context));

  /// The panes, the chat list's or the search panel first (spec M3-21).
  Widget _panes(BuildContext context) {
    final colors = context.colors;
    final divider = BorderSide(color: colors.line);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        DecoratedBox(
          decoration: BoxDecoration(border: BorderDirectional(end: divider)),
          child: const SizedBox(
            key: ValueKey('chat-list-pane'),
            width: SwitchloftSizes.chatListPane,
            child: ChatListOrSearch(),
          ),
        ),
        Expanded(
          child: ThreadArea(
            drawerOpen: _drawerOpen,
            onToggleDrawer: () => setState(() => _drawerOpen = !_drawerOpen),
          ),
        ),
        if (_drawerOpen)
          DecoratedBox(
            key: const ValueKey('details-drawer'),
            decoration: BoxDecoration(
              color: colors.surface,
              border: BorderDirectional(start: divider),
            ),
            // #85 fills it with the chat's details.
            child: const SizedBox(width: SwitchloftSizes.detailsDrawer),
          ),
      ],
    );
  }
}
