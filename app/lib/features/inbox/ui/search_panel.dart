import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart' show DateFormat;
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/text/text_direction.dart';
import '../../../core/theme/theme.dart';
import '../../../core/widgets/directional_icon.dart';
import '../../search/state/global_search.dart';
import '../../search/state/in_chat_search.dart';
import '../../thread/state/thread_controller.dart';
import '../../thread/ui/jump_to_date.dart';
import '../state/inbox_clock.dart';
import '../state/inbox_controller.dart';
import '../state/inbox_sessions.dart';
import 'chat_list_pane.dart';
import 'chat_time.dart';
import 'own_direction_text.dart';
import 'session_color.dart';

part 'search_panel.g.dart';

/// Asks the user for a range of days, starting at [initial]. Null when
/// cancelled.
typedef DateRangePicker = Future<DateTimeRange?> Function(
  BuildContext context,
  DateTimeRange? initial,
);

/// Material's date range picker, from 2009 (WhatsApp's first year) to
/// today.
Future<DateTimeRange?> pickDateRangeWithMaterial(
  BuildContext context,
  DateTimeRange? initial,
) => showDateRangePicker(
  context: context,
  firstDate: DateTime(2009),
  lastDate: DateTime.now(),
  initialDateRange: initial,
);

/// How the search panel asks for a range of days:
/// [pickDateRangeWithMaterial]. Tests set another.
@Riverpod(keepAlive: true)
DateRangePicker searchDateRangePicker(Ref ref) => pickDateRangeWithMaterial;

/// The key that goes with Shift and F, or with F alone, for the search
/// shortcuts: Cmd on macOS, Ctrl elsewhere (spec M3-21, R5, R6). They are
/// local bindings: #101 folds them into the full shortcut map.
SingleActivator _searchKey({bool shift = false}) =>
    defaultTargetPlatform == TargetPlatform.macOS
    ? SingleActivator(LogicalKeyboardKey.keyF, meta: true, shift: shift)
    : SingleActivator(LogicalKeyboardKey.keyF, control: true, shift: shift);

/// Opens the global search panel.
class OpenSearchIntent extends Intent {
  /// The intent.
  const OpenSearchIntent();
}

/// Opens the open chat's search bar.
class SearchInChatIntent extends Intent {
  /// The intent.
  const SearchInChatIntent();
}

/// The inbox's search shortcuts (spec M3-21, R5, R6): Ctrl+Shift+F
/// (Cmd+Shift+F on macOS) opens the search panel, and Ctrl+F (Cmd+F) the
/// open chat's search bar. The inbox takes the keyboard when it shows, so
/// they work before anything in it is focused.
class SearchShortcuts extends ConsumerWidget {
  /// The shortcuts for [child].
  const SearchShortcuts({super.key, required this.child});

  /// The inbox.
  final Widget child;

  @override
  Widget build(BuildContext context, WidgetRef ref) => Shortcuts(
    shortcuts: {
      _searchKey(shift: true): const OpenSearchIntent(),
      _searchKey(): const SearchInChatIntent(),
    },
    child: Actions(
      actions: {
        OpenSearchIntent: CallbackAction<OpenSearchIntent>(
          onInvoke: (_) {
            ref.read(globalSearchProvider.notifier).open();
            return null;
          },
        ),
        SearchInChatIntent: CallbackAction<SearchInChatIntent>(
          onInvoke: (_) {
            final open = ref.read(inboxControllerProvider).open;
            if (open != null) {
              ref.read(inChatSearchProvider(open).notifier).open();
            }
            return null;
          },
        ),
      },
      child: Focus(autofocus: true, skipTraversal: true, child: child),
    ),
  );
}

/// The compact search field at the top of the chat list (spec M3-21, R5):
/// it opens the search panel, whose field takes the typing.
class InboxSearchField extends ConsumerWidget {
  /// The field.
  const InboxSearchField({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final l10n = context.l10n;
    const shape = StadiumBorder();
    return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(12, 12, 12, 0),
      child: Semantics(
        button: true,
        label: l10n.searchOpen,
        excludeSemantics: true,
        child: Material(
          color: colors.surface2,
          shape: shape.copyWith(side: BorderSide(color: colors.line2)),
          child: InkWell(
            key: const ValueKey('inbox-search-field'),
            customBorder: shape,
            onTap: () => ref.read(globalSearchProvider.notifier).open(),
            child: SizedBox(
              height: 36,
              child: Row(
                children: [
                  const SizedBox(width: 12),
                  Icon(Icons.search, size: 18, color: colors.ink3),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      l10n.searchFieldHint,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.bodyMedium
                          ?.copyWith(color: colors.ink3),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The chat list pane, or the search panel in its place while it is open
/// (spec M3-21, R5).
class ChatListOrSearch extends ConsumerWidget {
  /// The pane.
  const ChatListOrSearch({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) =>
      ref.watch(globalSearchProvider.select((s) => s.open))
      ? const SearchPanel()
      : const ChatListPane();
}

/// The global search panel (spec M3-21, R5, R7): the field, the filters
/// (sessions, sender, dates), the line that only what this computer
/// stores is searched, and the hits grouped by chat. Escape or the close
/// button brings the chat list back.
class SearchPanel extends ConsumerStatefulWidget {
  /// The panel.
  const SearchPanel({super.key});

  @override
  ConsumerState<SearchPanel> createState() => _SearchPanelState();
}

class _SearchPanelState extends ConsumerState<SearchPanel> {
  late final TextEditingController _text;
  final FocusNode _field = FocusNode(debugLabel: 'search field');

  @override
  void initState() {
    super.initState();
    _text = TextEditingController(text: ref.read(globalSearchProvider).text);
    _focusField();
  }

  @override
  void dispose() {
    _text.dispose();
    _field.dispose();
    super.dispose();
  }

  /// Gives the field the keyboard after this frame: the inbox has it now.
  void _focusField() {
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted) _field.requestFocus();
    });
  }

  GlobalSearch get _search => ref.read(globalSearchProvider.notifier);

  @override
  Widget build(BuildContext context) {
    ref.listen(
      globalSearchProvider.select((s) => s.focusRequest),
      (_, _) => _focusField(),
    );
    final colors = context.colors;
    final l10n = context.l10n;
    final text = Theme.of(context).textTheme;
    return Shortcuts(
      shortcuts: const {
        SingleActivator(LogicalKeyboardKey.escape): DismissIntent(),
      },
      child: Actions(
        actions: {
          DismissIntent: CallbackAction<DismissIntent>(
            onInvoke: (_) {
              _search.close();
              return null;
            },
          ),
        },
        child: FocusTraversalGroup(
          child: ColoredBox(
            key: const ValueKey('search-panel'),
            color: colors.surface,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsetsDirectional.fromSTEB(4, 8, 12, 0),
                  child: Row(
                    children: [
                      IconButton(
                        tooltip: l10n.searchClose,
                        onPressed: _search.close,
                        icon: DirectionalIcon(
                          Icons.arrow_back,
                          color: colors.ink2,
                        ),
                      ),
                      Expanded(
                        child: TextField(
                          key: const ValueKey('search-field'),
                          controller: _text,
                          focusNode: _field,
                          onChanged: _search.setText,
                          textInputAction: TextInputAction.search,
                          decoration: InputDecoration(
                            isDense: true,
                            hintText: l10n.searchFieldHint,
                            prefixIcon: const Icon(Icons.search, size: 18),
                            suffixIcon: ValueListenableBuilder(
                              valueListenable: _text,
                              builder: (context, value, _) => value.text.isEmpty
                                  ? const SizedBox.shrink()
                                  : IconButton(
                                      tooltip: l10n.searchClear,
                                      icon: const Icon(Icons.close, size: 18),
                                      onPressed: () {
                                        _text.clear();
                                        _search.setText('');
                                      },
                                    ),
                            ),
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
                const _Filters(),
                Padding(
                  padding: const EdgeInsetsDirectional.fromSTEB(16, 8, 16, 8),
                  child: Row(
                    children: [
                      Icon(Icons.info_outline, size: 14, color: colors.ink3),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          l10n.searchLocalOnly,
                          style: text.bodySmall?.copyWith(color: colors.ink2),
                        ),
                      ),
                    ],
                  ),
                ),
                Divider(height: 1, color: colors.line),
                const Expanded(child: _Results()),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The panel's filters: a chip per session the inbox shows, the sender,
/// and the days.
class _Filters extends ConsumerStatefulWidget {
  const _Filters();

  @override
  ConsumerState<_Filters> createState() => _FiltersState();
}

class _FiltersState extends ConsumerState<_Filters> {
  late final TextEditingController _sender;

  @override
  void initState() {
    super.initState();
    _sender = TextEditingController(
      text: ref.read(globalSearchProvider).filters.sender,
    );
  }

  @override
  void dispose() {
    _sender.dispose();
    super.dispose();
  }

  GlobalSearch get _search => ref.read(globalSearchProvider.notifier);

  SearchFilters get _filters => ref.read(globalSearchProvider).filters;

  void _set({
    Set<SessionRef>? sessions,
    String? sender,
    DateTimeRange? range,
    bool clearDates = false,
  }) {
    final filters = _filters;
    _search.setFilters(
      SearchFilters(
        sessions: sessions ?? filters.sessions,
        sender: sender ?? filters.sender,
        from: clearDates ? null : (range?.start ?? filters.from),
        to: clearDates ? null : (range?.end ?? filters.to),
      ),
    );
  }

  Future<void> _pickDates() async {
    final SearchFilters(:from, :to) = _filters;
    final initial = from != null && to != null
        ? DateTimeRange(start: from, end: to)
        : null;
    final pick = ref.read(searchDateRangePickerProvider);
    final range = await pick(context, initial);
    if (range == null || !mounted) return;
    _set(range: range);
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final filters = ref.watch(globalSearchProvider.select((s) => s.filters));
    final sessions = ref.watch(inboxSessionsProvider);
    final locale = Localizations.localeOf(context).toLanguageTag();
    final SearchFilters(:from, :to) = filters;
    final dates = from != null && to != null
        ? l10n.searchDateRange(
            DateFormat.yMMMd(locale).format(from),
            DateFormat.yMMMd(locale).format(to),
          )
        : l10n.searchAnyDate;
    return Semantics(
      container: true,
      label: l10n.searchFiltersLabel,
      child: Padding(
        padding: const EdgeInsetsDirectional.fromSTEB(12, 8, 12, 0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (sessions.isNotEmpty) ...[
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final session in sessions)
                    _sessionChip(context, session, filters),
                ],
              ),
              const SizedBox(height: 8),
            ],
            TextField(
              key: const ValueKey('search-sender'),
              controller: _sender,
              onChanged: (sender) => _set(sender: sender),
              decoration: InputDecoration(
                isDense: true,
                hintText: l10n.searchSenderHint,
                prefixIcon: const Icon(Icons.person_outline, size: 18),
              ),
            ),
            const SizedBox(height: 8),
            Row(
              children: [
                Flexible(
                  child: ActionChip(
                    key: const ValueKey('search-dates'),
                    avatar: Icon(
                      Icons.event_outlined,
                      size: 16,
                      color: colors.ink2,
                    ),
                    label: Text(
                      dates,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                    onPressed: () => unawaited(_pickDates()),
                    visualDensity: VisualDensity.compact,
                    backgroundColor: colors.surface,
                    side: BorderSide(
                      color: from != null ? colors.accent : colors.line2,
                    ),
                    shape: const StadiumBorder(),
                  ),
                ),
                if (from != null)
                  IconButton(
                    tooltip: l10n.searchClearDates,
                    visualDensity: VisualDensity.compact,
                    onPressed: () => _set(clearDates: true),
                    icon: Icon(Icons.close, size: 16, color: colors.ink2),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _sessionChip(
    BuildContext context,
    SessionDto session,
    SearchFilters filters,
  ) {
    final colors = context.colors;
    final key = SessionRef(serverId: session.serverId, name: session.name);
    final selected = filters.sessions.contains(key);
    return FilterChip(
      key: ValueKey('search-session-${session.serverId}/${session.name}'),
      label: Text(session.name),
      selected: selected,
      showCheckmark: false,
      onSelected: (on) => _set(
        sessions: on
            ? {...filters.sessions, key}
            : ({...filters.sessions}..remove(key)),
      ),
      avatar: DecoratedBox(
        decoration: BoxDecoration(
          color: sessionColor(colors, session.color),
          shape: BoxShape.circle,
        ),
        child: const SizedBox.square(dimension: 10),
      ),
      visualDensity: VisualDensity.compact,
      labelStyle: Theme.of(context).textTheme.labelLarge
          ?.copyWith(color: selected ? colors.accent2 : colors.ink2),
      backgroundColor: colors.surface,
      selectedColor: colors.accentSoft,
      side: BorderSide(color: selected ? colors.accent : colors.line2),
      shape: const StadiumBorder(),
    );
  }
}

/// One row of the results: a chat's heading, or one of its hits.
sealed class _Row {
  const _Row(this.hit);

  /// The hit; for a heading, the chat's newest, for its name and session.
  final SearchHitDto hit;
}

final class _Heading extends _Row {
  const _Heading(super.hit);
}

final class _Hit extends _Row {
  const _Hit(super.hit);
}

/// How many rows before the end of the list the next page is asked for.
const int _prefetchRows = 5;

/// The hits, grouped by chat, or what stands in for them.
class _Results extends ConsumerWidget {
  const _Results();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final colors = context.colors;
    final search = ref.watch(globalSearchProvider);
    Widget message(String text, {String? action, VoidCallback? onAction}) =>
        Center(
          child: Padding(
            padding: const EdgeInsetsDirectional.all(24),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  text,
                  textAlign: TextAlign.center,
                  style: Theme.of(context).textTheme.bodyMedium
                      ?.copyWith(color: colors.ink2),
                ),
                if (action != null)
                  TextButton(onPressed: onAction, child: Text(action)),
              ],
            ),
          ),
        );
    if (!search.hasQuery) return message(l10n.searchPrompt);
    if (search.error != null) {
      return message(
        l10n.searchFailed,
        action: l10n.searchRetry,
        onAction: ref.read(globalSearchProvider.notifier).retry,
      );
    }
    if (search.hits.isEmpty) {
      return search.loading
          ? const Center(child: CircularProgressIndicator())
          : message(l10n.searchNoResults);
    }
    final rows = <_Row>[
      for (final group in search.groups) ...[
        _Heading(group.hits.first),
        for (final hit in group.hits) _Hit(hit),
      ],
    ];
    final more = search.next != null;
    return Semantics(
      container: true,
      label: l10n.searchResultsLabel,
      child: ListView.builder(
        key: const ValueKey('search-results'),
        itemCount: rows.length,
        itemBuilder: (context, index) {
          if (more && index >= rows.length - _prefetchRows) {
            SchedulerBinding.instance.addPostFrameCallback((_) {
              unawaited(ref.read(globalSearchProvider.notifier).loadMore());
            });
          }
          return switch (rows[index]) {
            // With the session: the same group can be in two sessions.
            _Heading(:final hit) => _ChatHeading(
              key: ValueKey(
                'chat:${hit.chat.serverId}/${hit.chat.session}/'
                '${hit.chat.chatId}',
              ),
              hit: hit,
            ),
            _Hit(:final hit) => _HitRow(
              key: ValueKey(
                'hit:${hit.msg.serverId}/${hit.msg.session}/${hit.msg.msgId}',
              ),
              hit: hit,
            ),
          };
        },
      ),
    );
  }
}

/// A chat's heading over its hits: the session's color, the chat's name
/// and the session's name.
class _ChatHeading extends StatelessWidget {
  const _ChatHeading({super.key, required this.hit});

  final SearchHitDto hit;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(16, 12, 16, 4),
      child: Row(
        children: [
          DecoratedBox(
            decoration: BoxDecoration(
              color: sessionColor(colors, hit.sessionColor),
              shape: BoxShape.circle,
            ),
            child: const SizedBox.square(dimension: 8),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: OwnDirectionText(
              hit.chatName,
              style: text.titleSmall?.copyWith(color: colors.ink),
            ),
          ),
          const SizedBox(width: 8),
          Text(
            hit.sessionName,
            style: text.labelSmall?.copyWith(color: colors.ink3),
          ),
        ],
      ),
    );
  }
}

/// One hit: its sender and time over its snippet. Selecting it opens its
/// chat at it (spec M3-21, R5).
class _HitRow extends ConsumerWidget {
  const _HitRow({super.key, required this.hit});

  final SearchHitDto hit;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final l10n = context.l10n;
    final text = Theme.of(context).textTheme;
    final now = ref.watch(inboxClockProvider)();
    final time = formatChatTime(
      hit.ts,
      now: now,
      locale: Localizations.localeOf(context).toLanguageTag(),
      yesterday: l10n.inboxYesterday,
    );
    final sender = hit.senderName ?? '';
    return Semantics(
      button: true,
      label: l10n.searchHitLabel(sender, time, hit.snippet.text),
      excludeSemantics: true,
      child: InkWell(
        onTap: () => unawaited(_open(context, ref)),
        child: Padding(
          padding: const EdgeInsetsDirectional.fromSTEB(32, 6, 16, 6),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: OwnDirectionText(
                      sender,
                      style: text.labelLarge?.copyWith(color: colors.ink2),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Text(
                    time,
                    style: text.labelSmall?.copyWith(color: colors.ink3),
                  ),
                ],
              ),
              const SizedBox(height: 2),
              SearchSnippet(
                key: const ValueKey('search-snippet'),
                snippet: hit.snippet,
                style: text.bodyMedium?.copyWith(color: colors.ink),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Future<void> _open(BuildContext context, WidgetRef ref) async {
    final jump = ref.read(globalSearchProvider.notifier).openHit(hit);
    // A chat that was open jumps at once: tell when it couldn't.
    await jumpAndTell(
      context,
      jump.then((result) => result ?? JumpResult.jumped),
    );
  }
}

/// A snippet's text, in the direction of its first strong character, with
/// its highlights in bold on the accent's soft color (spec M3-21, R4). The
/// highlights are UTF-16 offsets, as Dart's strings count.
class SearchSnippet extends StatelessWidget {
  /// [snippet] in [style], on at most [maxLines] lines.
  const SearchSnippet({
    super.key,
    required this.snippet,
    this.style,
    this.maxLines = 2,
  });

  /// The snippet.
  final SnippetDto snippet;

  /// The text's style.
  final TextStyle? style;

  /// The most lines it takes.
  final int maxLines;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final text = snippet.text;
    final marked = (style ?? const TextStyle()).copyWith(
      fontWeight: FontWeight.w700,
      backgroundColor: colors.accentSoft,
    );
    final spans = <TextSpan>[];
    var at = 0;
    for (final highlight in snippet.highlights) {
      final start = highlight.start.clamp(at, text.length);
      final end = highlight.end.clamp(start, text.length);
      if (start > at) spans.add(TextSpan(text: text.substring(at, start)));
      if (end > start) {
        spans.add(TextSpan(text: text.substring(start, end), style: marked));
      }
      at = end;
    }
    if (at < text.length) spans.add(TextSpan(text: text.substring(at)));
    final own = switch (firstStrongDirection(text)) {
      StrongDirection.rtl => TextDirection.rtl,
      StrongDirection.ltr || null => TextDirection.ltr,
    };
    return Text.rich(
      TextSpan(style: style, children: spans),
      maxLines: maxLines,
      overflow: TextOverflow.ellipsis,
      textDirection: own,
      textAlign: own == Directionality.of(context)
          ? TextAlign.start
          : TextAlign.end,
    );
  }
}
