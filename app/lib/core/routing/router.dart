import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../features/inbox/ui/inbox_screen.dart';
import '../../features/servers/ui/servers_screen.dart';
import '../../features/sessions/ui/sessions_screen.dart';
import '../../features/settings/ui/settings_screen.dart';
import '../shell/app_shell.dart';
import '../shell/destinations.dart';

part 'router.g.dart';

/// The screen of each destination.
Widget _screen(AppDestination destination) => switch (destination) {
  AppDestination.inbox => const InboxScreen(),
  AppDestination.sessions => const SessionsScreen(),
  AppDestination.servers => const ServersScreen(),
  AppDestination.settings => const SettingsScreen(),
};

/// The app's routes (spec M1-17, R1): `/` goes to `/inbox`, and each rail
/// destination is a branch of one [StatefulShellRoute], so the rail stays
/// and each branch keeps its state while another one is open.
GoRouter createRouter() => GoRouter(
  initialLocation: '/',
  routes: [
    GoRoute(path: '/', redirect: (_, _) => AppDestination.inbox.path),
    StatefulShellRoute.indexedStack(
      builder: (context, state, navigationShell) =>
          AppShell(navigationShell: navigationShell),
      branches: [
        for (final destination in AppDestination.values)
          StatefulShellBranch(
            routes: [
              GoRoute(
                path: destination.path,
                builder: (_, _) => _screen(destination),
              ),
            ],
          ),
      ],
    ),
  ],
);

/// The app's one router.
@Riverpod(keepAlive: true)
GoRouter router(Ref ref) {
  final router = createRouter();
  ref.onDispose(router.dispose);
  return router;
}
