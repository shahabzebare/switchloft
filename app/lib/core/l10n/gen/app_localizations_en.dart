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
  String get settingsSectionAppearance => 'Appearance';

  @override
  String get settingsSectionLanguage => 'Language';

  @override
  String get settingsSectionNotifications => 'Notifications';

  @override
  String get settingsSectionPrivacy => 'Privacy';

  @override
  String get settingsSectionStorage => 'Storage';

  @override
  String get settingsSectionShortcuts => 'Shortcuts';

  @override
  String get settingsSectionAbout => 'About';

  @override
  String get settingsComingLater =>
      'This section is coming in a later version.';

  @override
  String get settingsThemeSystem => 'System';

  @override
  String get settingsThemeLight => 'Light';

  @override
  String get settingsThemeDark => 'Dark';

  @override
  String get settingsLanguageSystem => 'System';

  @override
  String get settingsLanguageEnglish => 'English';

  @override
  String get settingsLanguageArabic => 'العربية';

  @override
  String get settingsSaveFailed =>
      'Couldn\'t save this choice. It applies until you quit Switchloft.';

  @override
  String settingsAboutAppVersion(String version) {
    return 'App version: $version';
  }

  @override
  String settingsAboutCoreVersion(String version) {
    return 'Core version: $version';
  }

  @override
  String get settingsAboutVersionUnknown => 'unknown';

  @override
  String get settingsAboutLicenses => 'Licenses';

  @override
  String get settingsAboutDisclaimer =>
      'Switchloft is an independent open-source project. It is not affiliated with, endorsed by or sponsored by WhatsApp, Meta or devlike.pro. WhatsApp is a trademark of Meta Platforms, Inc.';

  @override
  String get settingsPrivacyKeepPhoneNotifications =>
      'Keep phone notifications';

  @override
  String get settingsPrivacyOnlineOnFocus =>
      'Show me online while Switchloft is focused';

  @override
  String get settingsPrivacyOnlineNote =>
      'Any request to WhatsApp can show your account online for 90 seconds, and your phone gets no notifications while it\'s online.';

  @override
  String get settingsPrivacySaveFailed =>
      'Couldn\'t save this setting. Try again.';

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
