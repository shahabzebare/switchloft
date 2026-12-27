import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../state/inbox_controller.dart';
import '../state/inbox_filter.dart';
import '../state/inbox_sessions.dart';
import 'session_color.dart';

/// Whether the Labels chip shows. Nothing stores labels until #140, so no
/// session has any and the chip stays hidden (spec M3-09, design notes).
const bool _labelsStored = false;

/// The inbox's filters (spec M3-09, R5): All, Unread, Groups, Labels and
/// Archived, one at a time, and one chip per session, any number of them.
class FilterBar extends ConsumerWidget {
  /// The bar.
  const FilterBar({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final filter = ref.watch(inboxControllerProvider.select((s) => s.filter));
    final sessions = ref.watch(inboxSessionsProvider);
    final controller = ref.read(inboxControllerProvider.notifier);
    final views = {
      InboxView.all: l10n.inboxFilterAll,
      InboxView.unread: l10n.inboxFilterUnread,
      InboxView.groups: l10n.inboxFilterGroups,
      if (_labelsStored) InboxView.labels: l10n.inboxFilterLabels,
      InboxView.archived: l10n.inboxFilterArchived,
    };
    return FocusTraversalGroup(
      child: Padding(
        padding: const EdgeInsetsDirectional.fromSTEB(12, 12, 12, 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Semantics(
              container: true,
              label: l10n.inboxFiltersLabel,
              child: Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final MapEntry(key: view, value: label) in views.entries)
                    _Chip(
                      key: ValueKey('inbox-filter-${view.name}'),
                      label: label,
                      selected: filter.view == view,
                      onSelected: () => controller.setView(view),
                    ),
                ],
              ),
            ),
            if (sessions.isNotEmpty) ...[
              const SizedBox(height: 8),
              Semantics(
                container: true,
                label: l10n.inboxSessionsLabel,
                child: Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    for (final session in sessions)
                      _sessionChip(context, session, filter, controller),
                  ],
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _sessionChip(
    BuildContext context,
    SessionDto session,
    InboxFilter filter,
    InboxController controller,
  ) {
    final ref = SessionRef(serverId: session.serverId, name: session.name);
    return _Chip(
      key: ValueKey('inbox-session-${session.serverId}/${session.name}'),
      label: session.name,
      dot: sessionColor(context.colors, session.color),
      selected: filter.sessions.contains(ref),
      onSelected: () => controller.toggleSession(ref),
    );
  }
}

/// One chip of the bar, in the theme's tokens: a session's has a [dot] of
/// its color.
class _Chip extends StatelessWidget {
  const _Chip({
    super.key,
    required this.label,
    required this.selected,
    required this.onSelected,
    this.dot,
  });

  final String label;
  final bool selected;
  final VoidCallback onSelected;
  final Color? dot;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final dot = this.dot;
    return FilterChip(
      label: Text(label),
      selected: selected,
      showCheckmark: false,
      onSelected: (_) => onSelected(),
      avatar: dot == null
          ? null
          : DecoratedBox(
              decoration: BoxDecoration(color: dot, shape: BoxShape.circle),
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
