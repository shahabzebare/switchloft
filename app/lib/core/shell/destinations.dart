import 'package:material_ui/material_ui.dart';

/// The rail's items, in order, each with its route (spec M1-17, R1 and R2).
///
/// "Status and channels" and "Event monitor" join with their milestones
/// (v1.0, plan §5.3). Labels are English until localization (#38).
enum AppDestination {
  /// Chats from every session.
  inbox(
    path: '/inbox',
    label: 'Inbox',
    icon: Icons.forum_outlined,
    selectedIcon: Icons.forum,
  ),

  /// Sessions, grouped by server.
  sessions(
    path: '/sessions',
    label: 'Sessions',
    icon: Icons.switch_account_outlined,
    selectedIcon: Icons.switch_account,
  ),

  /// WAHA servers and their health.
  servers(
    path: '/servers',
    label: 'Servers',
    icon: Icons.dns_outlined,
    selectedIcon: Icons.dns,
  ),

  /// Settings, at the bottom of the rail.
  settings(
    path: '/settings',
    label: 'Settings',
    icon: Icons.settings_outlined,
    selectedIcon: Icons.settings,
  );

  const AppDestination({
    required this.path,
    required this.label,
    required this.icon,
    required this.selectedIcon,
  });

  /// Its route.
  final String path;

  /// Its name, in its tooltip and for screen readers.
  final String label;

  /// Its icon.
  final IconData icon;

  /// Its icon while it is open.
  final IconData selectedIcon;
}
