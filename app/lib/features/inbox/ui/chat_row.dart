import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import '../state/inbox_clock.dart';
import '../state/inbox_controller.dart';
import 'chat_preview.dart';
import 'chat_time.dart';
import 'own_direction_text.dart';
import 'session_color.dart';

/// One row of the chat list (spec M3-09, R3): an avatar, the name, the
/// session's chip and the time, then the preview, the muted icon and the
/// mention and unread badges. It is [SwitchloftSizes.chatRow] high, as the
/// list lays it out, and repaints on its own. A row whose DTO isn't cached
/// shows a [ChatRowSkeleton] and asks for it.
///
/// Its selectors only peek at the LRU, as they run on every change of the
/// list; the row counts as used once, when it shows for a chat (PR #240).
class ChatRowTile extends ConsumerStatefulWidget {
  /// The row of [chat]. [listFocused] says whether the list has the
  /// keyboard focus, which shows the selection as a ring.
  const ChatRowTile({super.key, required this.chat, this.listFocused = false});

  /// The chat.
  final ChatRef chat;

  /// Whether the list has the keyboard focus.
  final bool listFocused;

  @override
  ConsumerState<ChatRowTile> createState() => _ChatRowTileState();
}

class _ChatRowTileState extends ConsumerState<ChatRowTile> {
  @override
  void initState() {
    super.initState();
    _use();
  }

  @override
  void didUpdateWidget(ChatRowTile old) {
    super.didUpdateWidget(old);
    if (old.chat != widget.chat) _use();
  }

  /// The row shows: it counts as used in the LRU.
  void _use() => ref.read(inboxControllerProvider).row(widget.chat);

  @override
  Widget build(BuildContext context) {
    final chat = widget.chat;
    final listFocused = widget.listFocused;
    final row = ref.watch(inboxControllerProvider.select((s) => s.peek(chat)));
    final isOpen = ref.watch(
      inboxControllerProvider.select((s) => s.open == chat),
    );
    final isSelected = ref.watch(
      inboxControllerProvider.select((s) => s.selected == chat),
    );
    if (row == null) {
      ref.read(inboxControllerProvider.notifier).want(chat);
      return const RepaintBoundary(child: ChatRowSkeleton());
    }
    final colors = context.colors;
    final background = isOpen
        ? colors.accentSoft
        : isSelected
        ? colors.surface2
        : colors.surface;
    return RepaintBoundary(
      child: Semantics(
        button: true,
        selected: isSelected,
        child: Material(
          color: background,
          child: InkWell(
            canRequestFocus: false,
            onTap: () => ref.read(inboxControllerProvider.notifier).open(chat),
            hoverColor: colors.surface2,
            child: DecoratedBox(
              decoration: BoxDecoration(
                border: listFocused && isSelected
                    ? Border.all(color: colors.accent, width: 2)
                    : null,
              ),
              child: Padding(
                padding: const EdgeInsetsDirectional.symmetric(horizontal: 12),
                child: Row(
                  children: [
                    _Avatar(row: row),
                    const SizedBox(width: 12),
                    Expanded(child: _Lines(row: row)),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The two lines of a row: name, chip and time; preview and badges.
class _Lines extends ConsumerWidget {
  const _Lines({required this.row});

  final ChatRowDto row;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final l10n = context.l10n;
    final now = ref.watch(inboxClockProvider)();
    final time = formatChatTime(
      row.lastTs,
      now: now,
      locale: Localizations.localeOf(context).toLanguageTag(),
      yesterday: l10n.inboxYesterday,
    );
    final preview = chatPreview(
      row.preview,
      group: row.kind == ChatKindDto.group,
      l10n: l10n,
    );
    final unread = row.unread > 0;
    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: OwnDirectionText(
                row.displayName,
                style: text.titleSmall?.copyWith(
                  color: colors.ink,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            const SizedBox(width: 6),
            _SessionChip(row: row),
            const SizedBox(width: 6),
            Text(
              time,
              style: text.bodySmall?.copyWith(
                color: unread ? colors.accent2 : colors.ink3,
              ),
            ),
          ],
        ),
        const SizedBox(height: 4),
        Row(
          children: [
            if (preview.icon case final icon?) ...[
              Icon(icon, size: 16, color: colors.ink3),
              const SizedBox(width: 4),
            ],
            // In the UI's direction: its parts carry their own (R4).
            Expanded(
              child: Text(
                preview.text,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: text.bodyMedium?.copyWith(color: colors.ink2),
              ),
            ),
            if (row.muted) ...[
              const SizedBox(width: 4),
              Tooltip(
                message: l10n.inboxMuted,
                child: Icon(
                  Icons.volume_off_outlined,
                  size: 16,
                  color: colors.ink3,
                  semanticLabel: l10n.inboxMuted,
                ),
              ),
            ],
            if (row.unreadMentions > 0) ...[
              const SizedBox(width: 4),
              _MentionBadge(label: l10n.inboxMentioned),
            ],
            if (unread) ...[
              const SizedBox(width: 4),
              _UnreadBadge(count: row.unread, muted: row.muted),
            ],
          ],
        ),
      ],
    );
  }
}

/// The avatar until #80 loads pictures: the name's initials, or an icon for
/// a group, a broadcast list or a number, on a circle tinted with the
/// session's color.
class _Avatar extends StatelessWidget {
  const _Avatar({required this.row});

  final ChatRowDto row;

  static const double _size = 44;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final tint = sessionColor(colors, row.sessionColor);
    final initials = _initials(row.displayName);
    final icon = switch (row.kind) {
      ChatKindDto.group => Icons.group_outlined,
      ChatKindDto.broadcast => Icons.campaign_outlined,
      _ when initials.isEmpty => Icons.person_outline,
      _ => null,
    };
    return ExcludeSemantics(
      child: Container(
        width: _size,
        height: _size,
        alignment: AlignmentDirectional.center,
        decoration: BoxDecoration(
          color: Color.alphaBlend(tint.withValues(alpha: 0.18), colors.surface),
          shape: BoxShape.circle,
        ),
        child: icon != null
            ? Icon(icon, size: 22, color: colors.ink2)
            : Text(
                initials,
                style: Theme.of(context).textTheme.titleSmall
                    ?.copyWith(color: colors.ink, fontWeight: FontWeight.w600),
              ),
      ),
    );
  }

  /// The first letters of the first two words of [name]: none for a name
  /// that starts with no letter, such as a phone number.
  static String _initials(String name) {
    final words = name.trim().split(RegExp(r'\s+'));
    final letters = [
      for (final word in words.take(2))
        if (word.isNotEmpty) word.characters.first,
    ];
    if (letters.isEmpty ||
        !RegExp(r'\p{L}', unicode: true).hasMatch(letters.first)) {
      return '';
    }
    return letters
        .where((letter) => RegExp(r'\p{L}', unicode: true).hasMatch(letter))
        .join()
        .toUpperCase();
  }
}

/// The session's chip: a dot of its color and its name.
class _SessionChip extends StatelessWidget {
  const _SessionChip({required this.row});

  final ChatRowDto row;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Container(
      constraints: const BoxConstraints(maxWidth: 96),
      padding: const EdgeInsetsDirectional.fromSTEB(5, 1, 7, 1),
      decoration: BoxDecoration(
        border: Border.all(color: colors.line),
        borderRadius: const BorderRadius.all(Radius.circular(8)),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          DecoratedBox(
            decoration: BoxDecoration(
              color: sessionColor(colors, row.sessionColor),
              shape: BoxShape.circle,
            ),
            child: const SizedBox.square(dimension: 7),
          ),
          const SizedBox(width: 4),
          Flexible(
            child: Text(
              row.sessionName,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: Theme.of(context).textTheme.labelSmall
                  ?.copyWith(color: colors.ink2),
            ),
          ),
        ],
      ),
    );
  }
}

/// The `@` badge: unread messages mention the account.
class _MentionBadge extends StatelessWidget {
  const _MentionBadge({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Semantics(
      label: label,
      child: ExcludeSemantics(
        child: Container(
          width: 20,
          height: 20,
          decoration: BoxDecoration(
            color: colors.accent,
            shape: BoxShape.circle,
          ),
          child: Icon(Icons.alternate_email, size: 14, color: colors.onAccent),
        ),
      ),
    );
  }
}

/// How many messages are unread, in the app's language: green, or gray in a
/// muted chat.
class _UnreadBadge extends StatelessWidget {
  const _UnreadBadge({required this.count, required this.muted});

  final int count;
  final bool muted;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final locale = Localizations.localeOf(context).toLanguageTag();
    return Semantics(
      label: context.l10n.inboxUnread(count),
      child: ExcludeSemantics(
        child: Container(
          height: 20,
          constraints: const BoxConstraints(minWidth: 20),
          padding: const EdgeInsetsDirectional.symmetric(horizontal: 6),
          alignment: AlignmentDirectional.center,
          decoration: BoxDecoration(
            color: muted ? colors.ink3 : colors.accent,
            borderRadius: const BorderRadius.all(Radius.circular(10)),
          ),
          child: Text(
            NumberFormat.compact(locale: locale).format(count),
            style: Theme.of(context).textTheme.labelSmall
                ?.copyWith(color: colors.onAccent, fontWeight: FontWeight.w700),
          ),
        ),
      ),
    );
  }
}

/// A row without its content yet, of the rows' height: an avatar circle and
/// two bars.
class ChatRowSkeleton extends StatelessWidget {
  /// The skeleton.
  const ChatRowSkeleton({super.key});

  @override
  Widget build(BuildContext context) {
    final shade = context.colors.surface3;
    Widget bar(double width) => Container(
      width: width,
      height: 10,
      decoration: BoxDecoration(
        color: shade,
        borderRadius: const BorderRadius.all(Radius.circular(5)),
      ),
    );
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(horizontal: 12),
      child: Row(
        children: [
          Container(
            width: 44,
            height: 44,
            decoration: BoxDecoration(color: shade, shape: BoxShape.circle),
          ),
          const SizedBox(width: 12),
          Column(
            mainAxisAlignment: MainAxisAlignment.center,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [bar(140), const SizedBox(height: 10), bar(200)],
          ),
        ],
      ),
    );
  }
}
