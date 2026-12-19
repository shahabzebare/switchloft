// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for English (`en`).
class AppLocalizationsEn extends AppLocalizations {
  AppLocalizationsEn([String locale = 'en']) : super(locale);

  @override
  String get appName => 'Switchloft';

  @override
  String get tagline => 'All your sessions under one roof.';

  @override
  String get navInbox => 'Inbox';

  @override
  String get navSessions => 'Sessions';

  @override
  String get navServers => 'Servers';

  @override
  String get navSettings => 'Settings';

  @override
  String get inboxEmptyTitle => 'No chats yet';

  @override
  String get inboxEmptyMessage =>
      'Chats from all your sessions will show here.';

  @override
  String get sessionsEmptyTitle => 'No sessions yet';

  @override
  String get sessionsEmptyMessage =>
      'Sessions from all your servers will show here, grouped by server.';

  @override
  String get serversEmptyTitle => 'No servers yet';

  @override
  String get serversEmptyMessage =>
      'The WAHA servers you add will show here, with their health.';

  @override
  String get settingsTitle => 'Settings';

  @override
  String get settingsEmptyMessage =>
      'Appearance, language, notifications and privacy will show here.';

  @override
  String get spikesEntry => 'Spikes';

  @override
  String get coreStarting => 'Core starting';

  @override
  String coreReady(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count servers',
      one: '$count server',
    );
    return 'Core ready · $_temp0';
  }

  @override
  String coreError(String code, String message) {
    return 'Core error: $code ($message)';
  }

  @override
  String coreErrorOther(String error) {
    return 'Core error: $error';
  }
}
