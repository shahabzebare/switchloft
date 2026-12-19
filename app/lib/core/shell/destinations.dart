import 'package:material_ui/material_ui.dart';

import '../l10n/l10n.dart';

/// The rail's items, in order, each with its route (spec M1-17, R1 and R2).
///
/// "Status and channels" and "Event monitor" join with their milestones
/// (v1.0, plan §5.3).
enum AppDestination {
  /// Chats from every session.
  inbox(path: '/inbox', icon: Icons.forum_outlined, selectedIcon: Icons.forum),

  /// Sessions, grouped by server.
  sessions(
    path: '/sessions',
    icon: Icons.switch_account_outlined,
    selectedIcon: Icons.switch_account,
  ),

  /// WAHA servers and their health.
  servers(path: '/servers', icon: Icons.dns_outlined, selectedIcon: Icons.dns),

  /// Settings, at the bottom of the rail.
  settings(
    path: '/settings',
    icon: Icons.settings_outlined,
    selectedIcon: Icons.settings,
  );

  const AppDestination({
    required this.path,
    required this.icon,
    required this.selectedIcon,
  });

  /// Its route.
  final String path;

  /// Its name in [l10n]'s language, in its tooltip and for screen readers.
  String label(AppLocalizations l10n) => switch (this) {
    inbox => l10n.navInbox,
    sessions => l10n.navSessions,
    servers => l10n.navServers,
    settings => l10n.navSettings,
  };

  /// Its icon.
  final IconData icon;

  /// Its icon while it is open.
  final IconData selectedIcon;
}
