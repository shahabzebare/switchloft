import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/widgets/empty_state.dart';
import 'about_section.dart';
import 'choice_sections.dart';
import 'diagnostics_page.dart';
import 'settings_section.dart';
import 'storage_section.dart';

/// The Settings screen (spec M1-19, R1): the list of sections, and the open
/// section beside it. On a narrow window, the list sits above the section.
class SettingsScreen extends StatelessWidget {
  /// The screen, open on [section], or on About's Diagnostics page when
  /// [showDiagnostics] is set.
  const SettingsScreen({
    super.key,
    this.section = SettingsSection.appearance,
    this.showDiagnostics = false,
  });

  /// Below this width, the list sits above the content.
  static const double twoPaneMinWidth = 600;

  /// The list's width beside the content.
  static const double listWidth = 240;

  /// The open section.
  final SettingsSection section;

  /// Whether About's Diagnostics page is open (spec M5-05).
  final bool showDiagnostics;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final list = _SectionList(
      key: const ValueKey('settings-list'),
      selected: section,
    );
    final content = KeyedSubtree(
      key: const ValueKey('settings-content'),
      child: showDiagnostics
          ? const _PageContent(child: DiagnosticsPage())
          : _SectionContent(section: section),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        if (constraints.maxWidth < twoPaneMinWidth) {
          return SingleChildScrollView(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [list, const Divider(), content],
            ),
          );
        }
        return Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Container(
              width: listWidth,
              decoration: BoxDecoration(
                color: colors.surface,
                border: BorderDirectional(end: BorderSide(color: colors.line)),
              ),
              child: SingleChildScrollView(child: list),
            ),
            Expanded(
              child: section.isPlaceholder
                  ? Center(child: SingleChildScrollView(child: content))
                  : SingleChildScrollView(child: content),
            ),
          ],
        );
      },
    );
  }
}

/// The sections, under the screen's heading. Choosing one opens its route.
class _SectionList extends StatelessWidget {
  const _SectionList({super.key, required this.selected});

  final SettingsSection selected;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return FocusTraversalGroup(
      child: Padding(
        padding: const EdgeInsetsDirectional.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsetsDirectional.fromSTEB(12, 8, 12, 16),
              child: Text(
                context.l10n.settingsTitle,
                style: text.headlineSmall?.copyWith(color: context.colors.ink),
              ),
            ),
            for (final section in SettingsSection.values)
              Padding(
                padding: const EdgeInsetsDirectional.only(bottom: 2),
                child: _SectionItem(
                  key: ValueKey<SettingsSection>(section),
                  section: section,
                  isSelected: section == selected,
                  onPressed: () => context.go(section.path),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// One section in the list: its icon and name. It takes the keyboard focus,
/// shows a ring when it has it, and opens with Enter or Space.
class _SectionItem extends StatelessWidget {
  /// An item for [section].
  const _SectionItem({
    super.key,
    required this.section,
    required this.isSelected,
    required this.onPressed,
  });

  /// What it opens.
  final SettingsSection section;

  /// Whether [section] is open.
  final bool isSelected;

  /// Opens it.
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    // Hover and focus show as colors and the ring, as on the rail.
    final noOverlay = colors.ink.withValues(alpha: 0);
    return MergeSemantics(
      child: Semantics(
        selected: isSelected,
        child: TextButton.icon(
          onPressed: onPressed,
          icon: Icon(section.icon, size: 20),
          label: Text(section.label(context.l10n)),
          style: ButtonStyle(
            alignment: AlignmentDirectional.centerStart,
            minimumSize: const WidgetStatePropertyAll(Size.fromHeight(40)),
            padding: const WidgetStatePropertyAll(
              EdgeInsetsDirectional.symmetric(horizontal: 12),
            ),
            shape: const WidgetStatePropertyAll(
              RoundedRectangleBorder(
                borderRadius: BorderRadius.all(Radius.circular(10)),
              ),
            ),
            foregroundColor: WidgetStateProperty.resolveWith(
              (states) => isSelected
                  ? colors.accent
                  : states.contains(WidgetState.hovered) ||
                        states.contains(WidgetState.focused)
                  ? colors.ink
                  : colors.ink2,
            ),
            backgroundColor: WidgetStateProperty.resolveWith(
              (states) => isSelected
                  ? colors.accentSoft
                  : states.contains(WidgetState.hovered)
                  ? colors.surface2
                  : noOverlay,
            ),
            overlayColor: WidgetStateProperty.resolveWith(
              (states) => states.contains(WidgetState.pressed)
                  ? colors.accent.withValues(alpha: 0.12)
                  : noOverlay,
            ),
            side: WidgetStateProperty.resolveWith(
              (states) => states.contains(WidgetState.focused)
                  ? BorderSide(color: colors.accent, width: 2)
                  : BorderSide.none,
            ),
          ),
        ),
      ),
    );
  }
}

/// The open section: a placeholder (R5), or its heading and what it holds.
class _SectionContent extends StatelessWidget {
  const _SectionContent({required this.section});

  final SettingsSection section;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final body = switch (section) {
      SettingsSection.appearance => const AppearanceSection(),
      SettingsSection.language => const LanguageSection(),
      SettingsSection.storage => const StorageSection(),
      SettingsSection.about => const AboutSection(),
      SettingsSection.notifications ||
      SettingsSection.privacy ||
      SettingsSection.shortcuts => null,
    };
    if (body == null) {
      return Padding(
        padding: const EdgeInsetsDirectional.all(32),
        child: EmptyState(
          icon: section.icon,
          title: section.label(l10n),
          message: l10n.settingsComingLater,
        ),
      );
    }
    final text = Theme.of(context).textTheme;
    return _PageContent(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            section.label(l10n),
            style: text.headlineSmall?.copyWith(color: context.colors.ink),
          ),
          const SizedBox(height: 20),
          body,
        ],
      ),
    );
  }
}

/// What a section or a page of one shows, at the start of the content,
/// at most [maxWidth] wide.
class _PageContent extends StatelessWidget {
  const _PageContent({required this.child});

  /// A section's content is no wider than this, the report's preview too.
  static const double maxWidth = 640;

  final Widget child;

  @override
  Widget build(BuildContext context) => FocusTraversalGroup(
    child: Align(
      alignment: AlignmentDirectional.topStart,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: maxWidth),
        child: Padding(
          padding: const EdgeInsetsDirectional.fromSTEB(32, 28, 32, 32),
          child: child,
        ),
      ),
    ),
  );
}
