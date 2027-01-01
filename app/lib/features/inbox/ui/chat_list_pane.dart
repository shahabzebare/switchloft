import 'package:material_ui/material_ui.dart';

import '../../../core/theme/theme.dart';

import 'banner_slot.dart';
import 'chat_list.dart';
import 'filter_bar.dart';
import 'search_panel.dart';

/// The inbox's chat list pane (spec M3-09, R1): the search field (spec
/// M3-21, R5), the filter bar, the banner slot and the list.
class ChatListPane extends StatelessWidget {
  /// The pane.
  const ChatListPane({super.key});

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: context.colors.surface,
    child: const Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        InboxSearchField(),
        FilterBar(),
        InboxBannerSlot(),
        Expanded(child: ChatList()),
      ],
    ),
  );
}
