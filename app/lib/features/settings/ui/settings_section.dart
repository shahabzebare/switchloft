import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';

/// The sections of the Settings screen, in the order of its list (spec
/// M1-19, R1; plan §5.3).
enum SettingsSection {
  /// Light, dark or system.
  appearance(Icons.palette_outlined),

  /// English, Arabic or system.
  language(Icons.language),

  /// A placeholder until #83.
  notifications(Icons.notifications_outlined),

  /// Keep phone notifications, and online on focus (#82). #81 adds read
  /// receipts.
  privacy(Icons.lock_outline),

  /// The media cache and the database: their sizes, the cache's limit,
  /// automatic video downloads, and clearing the cache (spec M3-13).
  storage(Icons.storage_outlined),

  /// A placeholder until #101.
  shortcuts(Icons.keyboard_outlined),

  /// The versions, the licenses, the project link and the disclaimer.
  about(Icons.info_outline);

  const SettingsSection(this.icon);

  /// Its icon in the list.
  final IconData icon;

  /// Its route: `/settings/<name>`.
  String get path => '/settings/$name';

  /// Its name in [l10n]'s language, in the list and as its heading.
  String label(AppLocalizations l10n) => switch (this) {
    appearance => l10n.settingsSectionAppearance,
    language => l10n.settingsSectionLanguage,
    notifications => l10n.settingsSectionNotifications,
    privacy => l10n.settingsSectionPrivacy,
    storage => l10n.settingsSectionStorage,
    shortcuts => l10n.settingsSectionShortcuts,
    about => l10n.settingsSectionAbout,
  };

  /// Whether it only says that it comes in a later version (R5).
  bool get isPlaceholder => switch (this) {
    notifications || shortcuts => true,
    appearance || language || privacy || storage || about => false,
  };

  /// The section named [name] in a route, if there is one.
  static SettingsSection? byName(String? name) {
    for (final section in values) {
      if (section.name == name) return section;
    }
    return null;
  }
}
