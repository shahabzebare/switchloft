import 'dart:async';

import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart' show NumberFormat;
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../search/data/search_repository.dart';
import '../../search/state/in_chat_search.dart';

/// A thread with its search bar over it while the bar is open (spec M3-21,
/// R6).
class InChatSearchScope extends StatelessWidget {
  /// [child], the thread of [chat], under its search bar.
  const InChatSearchScope({super.key, required this.chat, required this.child});

  /// The chat.
  final ChatRef chat;

  /// The thread.
  final Widget child;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      InChatSearchBar(chat: chat),
      Expanded(child: child),
    ],
  );
}

/// The thread header's button that opens the search bar (spec M3-21, R6).
/// Ctrl+F (Cmd+F on macOS) does the same.
class InChatSearchButton extends ConsumerWidget {
  /// The button for [chat].
  const InChatSearchButton({super.key, required this.chat});

  /// The chat.
  final ChatRef chat;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final open = ref.watch(inChatSearchProvider(chat).select((s) => s.open));
    return IconButton(
      key: const ValueKey('in-chat-search-button'),
      tooltip: context.l10n.inChatSearchOpen,
      isSelected: open,
      onPressed: () => ref.read(inChatSearchProvider(chat).notifier).open(),
      icon: Icon(Icons.search, color: colors.ink2),
      selectedIcon: Icon(Icons.search, color: colors.accent),
    );
  }
}

/// Goes to the next hit, which is older.
class _NextIntent extends Intent {
  const _NextIntent();
}

/// Goes to the previous hit, which is newer.
class _PreviousIntent extends Intent {
  const _PreviousIntent();
}

/// The search bar over a thread (spec M3-21, R6): the field, the counter
/// ("2 of 15", "1,000+" past the core's count), and Previous and Next.
/// Enter is Next, to an older hit, Shift+Enter Previous, to a newer one,
/// Escape closes it. Nothing shows while it is closed.
class InChatSearchBar extends ConsumerStatefulWidget {
  /// The bar of [chat].
  const InChatSearchBar({super.key, required this.chat});

  /// The chat.
  final ChatRef chat;

  @override
  ConsumerState<InChatSearchBar> createState() => _InChatSearchBarState();
}

class _InChatSearchBarState extends ConsumerState<InChatSearchBar> {
  late final TextEditingController _text = TextEditingController(
    text: ref.read(inChatSearchProvider(widget.chat)).text,
  );
  final FocusNode _field = FocusNode(debugLabel: 'in-chat search field');

  @override
  void dispose() {
    _text.dispose();
    _field.dispose();
    super.dispose();
  }

  /// Gives the field the keyboard after this frame, once it shows.
  void _focusField() {
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted) _field.requestFocus();
    });
  }

  InChatSearch get _search =>
      ref.read(inChatSearchProvider(widget.chat).notifier);

  /// The counter's text: which hit shows of how many, or that none does.
  String _counter(BuildContext context, InChatSearchState state) {
    final l10n = context.l10n;
    final total = state.total;
    final index = state.index;
    if (!state.hasQuery || total == null) return '';
    if (total == 0 || index == null) return l10n.inChatSearchNoResults;
    final format = NumberFormat.decimalPattern(
      Localizations.localeOf(context).toLanguageTag(),
    );
    final of = total >= kSearchTotalCap
        ? l10n.inChatSearchMany(format.format(kSearchTotalCap))
        : format.format(total);
    return l10n.inChatSearchCounter(format.format(index + 1), of);
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(
      inChatSearchProvider(widget.chat).select((s) => s.focusRequest),
      (_, _) => _focusField(),
    );
    final state = ref.watch(inChatSearchProvider(widget.chat));
    if (!state.open) {
      if (_text.text.isNotEmpty) _text.clear();
      return const SizedBox.shrink();
    }
    final colors = context.colors;
    final l10n = context.l10n;
    final index = state.index;
    final canNext =
        index != null && (index + 1 < state.hits.length || state.next != null);
    final canPrevious = index != null && index > 0;
    return Shortcuts(
      shortcuts: const {
        SingleActivator(LogicalKeyboardKey.enter): _NextIntent(),
        SingleActivator(LogicalKeyboardKey.numpadEnter): _NextIntent(),
        SingleActivator(LogicalKeyboardKey.enter, shift: true):
            _PreviousIntent(),
        SingleActivator(LogicalKeyboardKey.numpadEnter, shift: true):
            _PreviousIntent(),
        SingleActivator(LogicalKeyboardKey.escape): DismissIntent(),
      },
      child: Actions(
        actions: {
          _NextIntent: CallbackAction<_NextIntent>(
            onInvoke: (_) {
              unawaited(_search.next());
              return null;
            },
          ),
          _PreviousIntent: CallbackAction<_PreviousIntent>(
            onInvoke: (_) {
              unawaited(_search.previous());
              return null;
            },
          ),
          DismissIntent: CallbackAction<DismissIntent>(
            onInvoke: (_) {
              _search.close();
              return null;
            },
          ),
        },
        child: FocusTraversalGroup(
          child: Container(
            key: const ValueKey('in-chat-search'),
            height: 48,
            padding: const EdgeInsetsDirectional.only(start: 12, end: 4),
            decoration: BoxDecoration(
              color: colors.surface,
              border: Border(bottom: BorderSide(color: colors.line)),
            ),
            child: Row(
              children: [
                Icon(Icons.search, size: 18, color: colors.ink3),
                const SizedBox(width: 8),
                Expanded(
                  child: TextField(
                    key: const ValueKey('in-chat-search-field'),
                    controller: _text,
                    focusNode: _field,
                    onChanged: _search.setText,
                    decoration: InputDecoration(
                      isDense: true,
                      border: InputBorder.none,
                      hintText: l10n.inChatSearchOpen,
                    ),
                  ),
                ),
                if (state.loading)
                  const Padding(
                    padding: EdgeInsetsDirectional.only(end: 8),
                    child: SizedBox.square(
                      dimension: 14,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    ),
                  ),
                Semantics(
                  liveRegion: true,
                  child: Text(
                    _counter(context, state),
                    key: const ValueKey('in-chat-search-counter'),
                    style: Theme.of(context).textTheme.labelMedium
                        ?.copyWith(color: colors.ink2),
                  ),
                ),
                const SizedBox(width: 4),
                // Newer hits are further down the thread, older ones up.
                IconButton(
                  tooltip: l10n.inChatSearchPrevious,
                  onPressed: canPrevious
                      ? () => unawaited(_search.previous())
                      : null,
                  icon: const Icon(Icons.keyboard_arrow_down),
                ),
                IconButton(
                  tooltip: l10n.inChatSearchNext,
                  onPressed: canNext ? () => unawaited(_search.next()) : null,
                  icon: const Icon(Icons.keyboard_arrow_up),
                ),
                IconButton(
                  tooltip: l10n.inChatSearchClose,
                  onPressed: _search.close,
                  icon: Icon(Icons.close, color: colors.ink2),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
