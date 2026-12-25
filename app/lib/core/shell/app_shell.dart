import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/servers/ui/server_dots.dart';
import '../l10n/l10n.dart';
import '../theme/theme.dart';
import 'core_status.dart';
import 'destinations.dart';

/// The desktop shell (spec M1-17, R1 and R2): the rail at the start, the
/// routed content beside it, and the line about the core below the content.
class AppShell extends StatefulWidget {
  /// A shell around [navigationShell], which holds the open branch.
  const AppShell({super.key, required this.navigationShell});

  /// The routed content. Its branches are [AppDestination.values], in order.
  final StatefulNavigationShell navigationShell;

  @override
  State<AppShell> createState() => _AppShellState();
}

class _AppShellState extends State<AppShell> {
  final Map<AppDestination, FocusNode> _railFocus = {
    for (final destination in AppDestination.values)
      destination: FocusNode(debugLabel: 'rail ${destination.name}'),
  };

  @override
  void dispose() {
    for (final node in _railFocus.values) {
      node.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final shell = widget.navigationShell;
    final selected = AppDestination.values[shell.currentIndex];
    return Actions(
      actions: {
        NextFocusIntent: _LeaveEmptyScope.next(
          _railFocus[AppDestination.values.first]!,
        ),
        PreviousFocusIntent: _LeaveEmptyScope.previous(
          _railFocus[AppDestination.values.last]!,
        ),
      },
      child: Scaffold(
        body: Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            AppRail(
              selected: selected,
              focusNodes: _railFocus,
              // One connection dot per server (spec M1-20, R9).
              bottomSlot: const ServerDots(),
              // Choosing the open item again goes back to its first screen.
              onSelected: (destination) => shell.goBranch(
                destination.index,
                initialLocation: destination == selected,
              ),
            ),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: shell),
                  const CoreStatusBar(),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Tab and Shift+Tab, also from a screen with nothing to focus.
///
/// Each branch has a Navigator, and its route's focus scope takes the focus
/// when the branch opens. When the screen has nothing focusable, Flutter's
/// traversal stays in that empty scope, so Tab would never reach the rail.
/// From there, this moves the focus to [rail]; anywhere else, Tab works as
/// usual.
final class _LeaveEmptyScope<T extends Intent> extends Action<T> {
  _LeaveEmptyScope._(this.rail, this.forward);

  /// Tab: from an empty screen, to the first rail item.
  static _LeaveEmptyScope<NextFocusIntent> next(FocusNode rail) =>
      _LeaveEmptyScope._(rail, true);

  /// Shift+Tab: from an empty screen, to the last rail item.
  static _LeaveEmptyScope<PreviousFocusIntent> previous(FocusNode rail) =>
      _LeaveEmptyScope._(rail, false);

  final FocusNode rail;
  final bool forward;

  @override
  bool invoke(T intent) {
    final current = primaryFocus;
    if (current == null) return false;
    if (current is FocusScopeNode && current.traversalDescendants.isEmpty) {
      rail.requestFocus();
      return true;
    }
    return forward ? current.nextFocus() : current.previousFocus();
  }

  @override
  KeyEventResult toKeyEventResult(T intent, bool invokeResult) => invokeResult
      ? KeyEventResult.handled
      : KeyEventResult.skipRemainingHandlers;
}

/// The navigation rail, as in the blueprint: icons with tooltips, the
/// destinations at the top and Settings at the bottom.
class AppRail extends StatelessWidget {
  /// A rail with [selected] open.
  const AppRail({
    super.key,
    required this.selected,
    required this.onSelected,
    this.focusNodes = const {},
    this.bottomSlot,
  });

  /// Its width.
  static const double width = 64;

  /// The open destination.
  final AppDestination selected;

  /// Called with the destination the user chose.
  final ValueChanged<AppDestination> onSelected;

  /// The items' focus nodes, by destination. An item without one makes its
  /// own.
  final Map<AppDestination, FocusNode> focusNodes;

  /// Shown above Settings: the servers' connection dots (spec M1-20, R9).
  final Widget? bottomSlot;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    Widget item(AppDestination destination) => RailItem(
      key: ValueKey<AppDestination>(destination),
      destination: destination,
      isSelected: destination == selected,
      focusNode: focusNodes[destination],
      onPressed: () => onSelected(destination),
    );

    return Container(
      key: const ValueKey('rail'),
      width: width,
      padding: const EdgeInsetsDirectional.symmetric(vertical: 10),
      decoration: BoxDecoration(
        color: colors.surface2,
        border: BorderDirectional(end: BorderSide(color: colors.line)),
      ),
      child: FocusTraversalGroup(
        child: Column(
          children: [
            for (final destination in AppDestination.values)
              if (destination != AppDestination.settings)
                Padding(
                  padding: const EdgeInsetsDirectional.only(bottom: 4),
                  child: item(destination),
                ),
            const Spacer(),
            ?bottomSlot,
            item(AppDestination.settings),
          ],
        ),
      ),
    );
  }
}

/// One destination on the rail: its icon, with its name as the tooltip. It
/// takes the keyboard focus, shows a ring when it has it, and opens with
/// Enter or Space.
class RailItem extends StatelessWidget {
  /// An item for [destination].
  const RailItem({
    super.key,
    required this.destination,
    required this.isSelected,
    required this.onPressed,
    this.focusNode,
  });

  /// What it opens.
  final AppDestination destination;

  /// Whether [destination] is open.
  final bool isSelected;

  /// Opens it.
  final VoidCallback onPressed;

  /// Its focus node, if the rail keeps one for it.
  final FocusNode? focusNode;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    // Hover and focus show as colors and the ring, not as Material's
    // overlay on top of them.
    final noOverlay = colors.ink.withValues(alpha: 0);
    return IconButton(
      isSelected: isSelected,
      icon: Icon(destination.icon),
      selectedIcon: Icon(destination.selectedIcon),
      tooltip: destination.label(context.l10n),
      focusNode: focusNode,
      onPressed: onPressed,
      style: ButtonStyle(
        fixedSize: const WidgetStatePropertyAll(Size.square(40)),
        iconSize: const WidgetStatePropertyAll(22),
        shape: const WidgetStatePropertyAll(
          RoundedRectangleBorder(
            borderRadius: BorderRadius.all(Radius.circular(10)),
          ),
        ),
        foregroundColor: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.selected)
              ? colors.accent
              : states.contains(WidgetState.hovered) ||
                    states.contains(WidgetState.focused)
              ? colors.ink
              : colors.ink3,
        ),
        backgroundColor: WidgetStateProperty.resolveWith(
          (states) => states.contains(WidgetState.selected)
              ? colors.accentSoft
              : states.contains(WidgetState.hovered)
              ? colors.surface3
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
    );
  }
}
