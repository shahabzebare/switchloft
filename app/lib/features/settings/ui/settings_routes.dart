import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/shell/destinations.dart';
import 'diagnostics_page.dart';
import 'settings_screen.dart';
import 'settings_section.dart';

/// The one page of every Settings route, so that another section opens in
/// place: the list stays, and nothing slides.
const _page = ValueKey('settings');

/// The Settings routes (spec M1-19, R1): `/settings` opens Appearance, and
/// `/settings/:section` that section. An unknown section goes to
/// `/settings`.
List<RouteBase> settingsRoutes() => [
  GoRoute(
    path: AppDestination.settings.path,
    pageBuilder: (_, _) =>
        const NoTransitionPage(key: _page, child: SettingsScreen()),
  ),
  // Before `:section`, which would take `about` and drop the rest.
  GoRoute(
    path: DiagnosticsPage.path,
    pageBuilder: (_, _) => const NoTransitionPage(
      key: _page,
      child: SettingsScreen(
        section: SettingsSection.about,
        showDiagnostics: true,
      ),
    ),
  ),
  GoRoute(
    path: '${AppDestination.settings.path}/:section',
    redirect: (_, state) =>
        _section(state) == null ? AppDestination.settings.path : null,
    pageBuilder: (_, state) => NoTransitionPage(
      key: _page,
      child: SettingsScreen(
        section: _section(state) ?? SettingsSection.appearance,
      ),
    ),
  ),
];

SettingsSection? _section(GoRouterState state) =>
    SettingsSection.byName(state.pathParameters['section']);
