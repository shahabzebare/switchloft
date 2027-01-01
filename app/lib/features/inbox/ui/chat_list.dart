import 'dart:async';

import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import '../../../core/widgets/visible_rows.dart';
import '../data/inbox_repository.dart';
import '../state/inbox_controller.dart';
import 'chat_row.dart';

/// How many rows before the end of the loaded ones the next page is asked
/// for (spec M3-09, R2).
const int _prefetchRows = 15;

/// The chat list (spec M3-09, R2, R8): a [ListView.builder] of rows of a
/// fixed height, which loads the next page as the user nears the end. Up
/// and Down move the selection and Enter opens the chat; the list is one
/// stop of the focus traversal.
class ChatList extends ConsumerStatefulWidget {
  /// The list.
  const ChatList({super.key});

  @override
  ConsumerState<ChatList> createState() => _ChatListState();
}

class _ChatListState extends ConsumerState<ChatList> {
  final FocusNode _focus = FocusNode(debugLabel: 'inbox list');
  final ScrollController _scroll = ScrollController();
  bool _loadScheduled = false;

  /// Asks for the avatars of the rows that show: read here, as `ref` can't
  /// be used in [dispose].
  late final InboxRepository _avatars = ref.read(inboxRepositoryProvider);

  @override
  void initState() {
    super.initState();
    // Read now, for [dispose].
    _avatars;
  }

  @override
  void dispose() {
    // The list shows nothing any more: the core drops the avatars it still
    // waits to fetch for it (PR #251 review).
    _askForAvatars(const []);
    _focus.dispose();
    _scroll.dispose();
    super.dispose();
  }

  InboxController get _controller => ref.read(inboxControllerProvider.notifier);

  /// Asks for the next page after this frame, once.
  void _loadMoreSoon() {
    if (_loadScheduled) return;
    _loadScheduled = true;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      _loadScheduled = false;
      if (mounted) _controller.loadMore();
    });
  }

  /// Scrolls the list so that the row of [chat] shows whole.
  void _reveal(ChatRef? chat) {
    if (chat == null || !_scroll.hasClients) return;
    final entries = ref.read(inboxControllerProvider).entries;
    final index = entries.indexWhere((entry) => entry.chat == chat);
    if (index < 0) return;
    const extent = SwitchloftSizes.chatRow;
    final position = _scroll.position;
    final top = index * extent;
    if (top < position.pixels) {
      _scroll.jumpTo(top);
    } else if (top + extent > position.pixels + position.viewportDimension) {
      _scroll.jumpTo(
        (top + extent - position.viewportDimension).clamp(
          position.minScrollExtent,
          position.maxScrollExtent,
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(
      inboxControllerProvider.select((s) => s.selected),
      (_, selected) => _reveal(selected),
    );
    final view = ref.watch(
      inboxControllerProvider.select(
        (s) => (
          list: s.list,
          hasMore: s.hasMore,
          more: s.isLoadingMore,
          failed: s.error != null,
        ),
      ),
    );
    final l10n = context.l10n;
    return FocusTraversalGroup(
      child: Shortcuts(
        shortcuts: const {
          SingleActivator(LogicalKeyboardKey.arrowDown): _MoveIntent(1),
          SingleActivator(LogicalKeyboardKey.arrowUp): _MoveIntent(-1),
          SingleActivator(LogicalKeyboardKey.enter): _OpenIntent(),
          SingleActivator(LogicalKeyboardKey.numpadEnter): _OpenIntent(),
        },
        child: Actions(
          actions: {
            _MoveIntent: CallbackAction<_MoveIntent>(
              onInvoke: (intent) => _controller.moveSelection(intent.delta),
            ),
            _OpenIntent: CallbackAction<_OpenIntent>(
              onInvoke: (_) => _controller.openSelected(),
            ),
          },
          child: Focus(
            key: const ValueKey('inbox-list'),
            focusNode: _focus,
            onFocusChange: (focused) {
              if (focused) _controller.focusList();
              setState(() {});
            },
            child: Semantics(
              label: l10n.inboxListLabel,
              container: true,
              child: view.list.when(
                loading: () => const _Skeletons(),
                error: (_, _) => _Message(
                  text: l10n.inboxLoadFailed,
                  action: l10n.inboxRetry,
                  onAction: _controller.retry,
                ),
                data: (entries) => entries.isEmpty
                    ? _Message(text: l10n.inboxListEmpty)
                    : _list(entries, view.hasMore, view.more, view.failed),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _list(
    List<InboxEntry> entries,
    bool hasMore,
    bool loadingMore,
    bool failed,
  ) {
    final places = {
      for (final (index, entry) in entries.indexed) entry.chat: index,
    };
    // A page that failed after the first: a row to try it again.
    final retryRow = failed && hasMore;
    return VisibleRows(
      controller: _scroll,
      itemExtent: SwitchloftSizes.chatRow,
      itemCount: entries.length,
      rows: entries,
      onVisible: (start, end) => _ensureAvatars(entries, start, end),
      child: ListView.builder(
        key: const ValueKey('inbox-list-view'),
        controller: _scroll,
        itemExtent: SwitchloftSizes.chatRow,
        addRepaintBoundaries: false,
        itemCount: entries.length + (retryRow ? 1 : 0),
        findChildIndexCallback: (key) =>
            key is ValueKey<ChatRef> ? places[key.value] : null,
        itemBuilder: (context, index) {
          if (index >= entries.length) {
            return _RetryRow(onRetry: _controller.loadMore);
          }
          if (hasMore && !loadingMore && !failed) {
            if (index >= entries.length - _prefetchRows) _loadMoreSoon();
          }
          final chat = entries[index].chat;
          return ChatRowTile(
            key: ValueKey<ChatRef>(chat),
            chat: chat,
            listFocused: _focus.hasFocus,
          );
        },
      ),
    );
  }

  /// Asks the core for the avatars of the rows from [start] to before
  /// [end], which show now that scrolling has stopped (spec M3-17, R2).
  void _ensureAvatars(List<InboxEntry> entries, int start, int end) {
    final chats = [
      for (final entry in entries.sublist(
        start,
        end.clamp(start, entries.length),
      ))
        entry.chat,
    ];
    _askForAvatars(chats);
  }

  /// Tells the core which chats' avatars the list shows now.
  void _askForAvatars(List<ChatRef> chats) {
    unawaited(
      _avatars
          .ensureAvatars(chats)
          .catchError(
            // Its type only: the text could say anything. The next stop asks
            // again.
            (Object error) => debugPrint(
              'Switchloft: avatars were not asked for: ${error.runtimeType}',
            ),
          ),
    );
  }
}

/// Moves the selection by [delta] rows.
class _MoveIntent extends Intent {
  const _MoveIntent(this.delta);

  final int delta;
}

/// Opens the selected chat.
class _OpenIntent extends Intent {
  const _OpenIntent();
}

/// What the list shows while its first page is on its way: rows without
/// content, of the rows' height.
class _Skeletons extends StatelessWidget {
  const _Skeletons();

  @override
  Widget build(BuildContext context) => ListView.builder(
    physics: const NeverScrollableScrollPhysics(),
    itemExtent: SwitchloftSizes.chatRow,
    itemCount: 8,
    itemBuilder: (_, _) => const ChatRowSkeleton(),
  );
}

/// A line in the middle of the list, and a button under it if [action] is
/// set.
class _Message extends StatelessWidget {
  const _Message({required this.text, this.action, this.onAction});

  final String text;
  final String? action;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    final action = this.action;
    return Center(
      child: Padding(
        padding: const EdgeInsetsDirectional.all(16),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              text,
              textAlign: TextAlign.center,
              style: Theme.of(context).textTheme.bodyMedium
                  ?.copyWith(color: context.colors.ink2),
            ),
            if (action != null)
              TextButton(onPressed: onAction, child: Text(action)),
          ],
        ),
      ),
    );
  }
}

/// The last row of the list when its next page failed: why, and a button
/// that tries again. The rows' height.
class _RetryRow extends StatelessWidget {
  const _RetryRow({required this.onRetry});

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(horizontal: 16),
      child: Row(
        children: [
          Expanded(
            child: Text(
              l10n.inboxLoadFailed,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: Theme.of(context).textTheme.bodySmall
                  ?.copyWith(color: context.colors.ink2),
            ),
          ),
          TextButton(onPressed: onRetry, child: Text(l10n.inboxRetry)),
        ],
      ),
    );
  }
}
