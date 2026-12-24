import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:intl/intl.dart' as intl;

import 'app_localizations_ar.dart';
import 'app_localizations_en.dart';

// ignore_for_file: type=lint

/// Callers can lookup localized strings with an instance of AppLocalizations
/// returned by `AppLocalizations.of(context)`.
///
/// Applications need to include `AppLocalizations.delegate()` in their app's
/// `localizationDelegates` list, and the locales they support in the app's
/// `supportedLocales` list. For example:
///
/// ```dart
/// import 'gen/app_localizations.dart';
///
/// return MaterialApp(
///   localizationsDelegates: AppLocalizations.localizationsDelegates,
///   supportedLocales: AppLocalizations.supportedLocales,
///   home: MyApplicationHome(),
/// );
/// ```
///
/// ## Update pubspec.yaml
///
/// Please make sure to update your pubspec.yaml to include the following
/// packages:
///
/// ```yaml
/// dependencies:
///   # Internationalization support.
///   flutter_localizations:
///     sdk: flutter
///   intl: any # Use the pinned version from flutter_localizations
///
///   # Rest of dependencies
/// ```
///
/// ## iOS Applications
///
/// iOS applications define key application metadata, including supported
/// locales, in an Info.plist file that is built into the application bundle.
/// To configure the locales supported by your app, you’ll need to edit this
/// file.
///
/// First, open your project’s ios/Runner.xcworkspace Xcode workspace file.
/// Then, in the Project Navigator, open the Info.plist file under the Runner
/// project’s Runner folder.
///
/// Next, select the Information Property List item, select Add Item from the
/// Editor menu, then select Localizations from the pop-up menu.
///
/// Select and expand the newly-created Localizations item then, for each
/// locale your application supports, add a new item and select the locale
/// you wish to add from the pop-up menu in the Value field. This list should
/// be consistent with the languages listed in the AppLocalizations.supportedLocales
/// property.
abstract class AppLocalizations {
  AppLocalizations(String locale)
    : localeName = intl.Intl.canonicalizedLocale(locale.toString());

  final String localeName;

  static AppLocalizations of(BuildContext context) {
    return Localizations.of<AppLocalizations>(context, AppLocalizations)!;
  }

  static const LocalizationsDelegate<AppLocalizations> delegate =
      _AppLocalizationsDelegate();

  /// A list of this localizations delegate along with the default localizations
  /// delegates.
  ///
  /// Returns a list of localizations delegates containing this delegate along with
  /// GlobalMaterialLocalizations.delegate, GlobalCupertinoLocalizations.delegate,
  /// and GlobalWidgetsLocalizations.delegate.
  ///
  /// Additional delegates can be added by appending to this list in
  /// MaterialApp. This list does not have to be used at all if a custom list
  /// of delegates is preferred or required.
  static const List<LocalizationsDelegate<dynamic>> localizationsDelegates =
      <LocalizationsDelegate<dynamic>>[
        delegate,
        GlobalMaterialLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
      ];

  /// A list of this localizations delegate's supported locales.
  static const List<Locale> supportedLocales = <Locale>[
    Locale('en'),
    Locale('ar'),
  ];

  /// The app's name, shown as the wordmark. Never translate it: it is "Switchloft" in every language (brand/README.md).
  ///
  /// In en, this message translates to:
  /// **'Switchloft'**
  String get appName;

  /// The brand tagline (brand/README.md), under the wordmark on the Inbox screen. A session is one WhatsApp account connected through a WAHA server.
  ///
  /// In en, this message translates to:
  /// **'All your sessions under one roof.'**
  String get tagline;

  /// Navigation rail item, shown as its tooltip and read by screen readers: the Inbox screen, with the chats from every session.
  ///
  /// In en, this message translates to:
  /// **'Inbox'**
  String get navInbox;

  /// Navigation rail item, shown as its tooltip and read by screen readers: the Sessions screen, which lists the WhatsApp accounts (sessions) on every server.
  ///
  /// In en, this message translates to:
  /// **'Sessions'**
  String get navSessions;

  /// Navigation rail item, shown as its tooltip and read by screen readers: the Servers screen, which lists the WAHA servers the app connects to.
  ///
  /// In en, this message translates to:
  /// **'Servers'**
  String get navServers;

  /// Navigation rail item, shown as its tooltip and read by screen readers: the Settings screen.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get navSettings;

  /// Heading on the Inbox screen while it has no chats.
  ///
  /// In en, this message translates to:
  /// **'No chats yet'**
  String get inboxEmptyTitle;

  /// Line under the heading on the Inbox screen while it has no chats.
  ///
  /// In en, this message translates to:
  /// **'Chats from all your sessions will show here.'**
  String get inboxEmptyMessage;

  /// Heading on the Sessions screen while it has no sessions. A session is one WhatsApp account connected through a WAHA server.
  ///
  /// In en, this message translates to:
  /// **'No sessions yet'**
  String get sessionsEmptyTitle;

  /// Line under the heading on the Sessions screen while it has no sessions.
  ///
  /// In en, this message translates to:
  /// **'Sessions from all your servers will show here, grouped by server.'**
  String get sessionsEmptyMessage;

  /// Heading on the Servers screen while no server has been added.
  ///
  /// In en, this message translates to:
  /// **'No servers yet'**
  String get serversEmptyTitle;

  /// Line under the heading on the Servers screen while no server has been added. WAHA is a product name: keep it in Latin letters. Health: whether each server works.
  ///
  /// In en, this message translates to:
  /// **'The WAHA servers you add will show here, with their health.'**
  String get serversEmptyMessage;

  /// Heading of the Settings screen.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get settingsTitle;

  /// Settings section in the list of sections and its heading: light or dark theme.
  ///
  /// In en, this message translates to:
  /// **'Appearance'**
  String get settingsSectionAppearance;

  /// Settings section in the list of sections and its heading: the language of the app.
  ///
  /// In en, this message translates to:
  /// **'Language'**
  String get settingsSectionLanguage;

  /// Settings section in the list of sections and its heading: desktop notifications for new messages.
  ///
  /// In en, this message translates to:
  /// **'Notifications'**
  String get settingsSectionNotifications;

  /// Settings section in the list of sections and its heading: privacy options such as read receipts.
  ///
  /// In en, this message translates to:
  /// **'Privacy'**
  String get settingsSectionPrivacy;

  /// Settings section in the list of sections and its heading: disk space used by downloaded media.
  ///
  /// In en, this message translates to:
  /// **'Storage'**
  String get settingsSectionStorage;

  /// Settings section in the list of sections and its heading: keyboard shortcuts.
  ///
  /// In en, this message translates to:
  /// **'Shortcuts'**
  String get settingsSectionShortcuts;

  /// Settings section in the list of sections and its heading: the app's versions, licenses, project link and disclaimer.
  ///
  /// In en, this message translates to:
  /// **'About'**
  String get settingsSectionAbout;

  /// Line under the heading of a Settings section that isn't built yet (Notifications, Privacy, Storage or Shortcuts).
  ///
  /// In en, this message translates to:
  /// **'This section is coming in a later version.'**
  String get settingsComingLater;

  /// Appearance option: light or dark, as the operating system is set.
  ///
  /// In en, this message translates to:
  /// **'System'**
  String get settingsThemeSystem;

  /// Appearance option: the light theme.
  ///
  /// In en, this message translates to:
  /// **'Light'**
  String get settingsThemeLight;

  /// Appearance option: the dark theme.
  ///
  /// In en, this message translates to:
  /// **'Dark'**
  String get settingsThemeDark;

  /// Language option: the operating system's language (Arabic for an Arabic system, otherwise English).
  ///
  /// In en, this message translates to:
  /// **'System'**
  String get settingsLanguageSystem;

  /// Language option: English. Never translate it: each language is named in its own language, so that anybody can find theirs. It is "English" in every language.
  ///
  /// In en, this message translates to:
  /// **'English'**
  String get settingsLanguageEnglish;

  /// Language option: Arabic. Never translate it: each language is named in its own language, so that anybody can find theirs. It is "العربية" in every language.
  ///
  /// In en, this message translates to:
  /// **'العربية'**
  String get settingsLanguageArabic;

  /// Message at the bottom of the window when a choice in Settings could not be stored: the app uses it now, but forgets it when it quits.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t save this choice. It applies until you quit Switchloft.'**
  String get settingsSaveFailed;

  /// About section: the version of the app.
  ///
  /// In en, this message translates to:
  /// **'App version: {version}'**
  String settingsAboutAppVersion(String version);

  /// About section: the version of the app's core (its engine, written in Rust).
  ///
  /// In en, this message translates to:
  /// **'Core version: {version}'**
  String settingsAboutCoreVersion(String version);

  /// About section: shown in place of a version number when the core did not start, so the versions are not known.
  ///
  /// In en, this message translates to:
  /// **'unknown'**
  String get settingsAboutVersionUnknown;

  /// About section: button that opens the licenses of the app and of everything it includes.
  ///
  /// In en, this message translates to:
  /// **'Licenses'**
  String get settingsAboutLicenses;

  /// About section: the legal disclaimer, word for word from brand/README.md. Keep the names WhatsApp, Meta, devlike.pro and Meta Platforms, Inc. in Latin letters, as they are. In a right-to-left language, end it with a left-to-right mark (\u200e) after "Inc.", so that the period stays on the name.
  ///
  /// In en, this message translates to:
  /// **'Switchloft is an independent open-source project. It is not affiliated with, endorsed by or sponsored by WhatsApp, Meta or devlike.pro. WhatsApp is a trademark of Meta Platforms, Inc.'**
  String get settingsAboutDisclaimer;

  /// Privacy section: switch, on by default. While Switchloft is open but not used for a minute, it tells WhatsApp that the account is offline, so that the user's phone keeps getting notifications.
  ///
  /// In en, this message translates to:
  /// **'Keep phone notifications'**
  String get settingsPrivacyKeepPhoneNotifications;

  /// Privacy section: switch, off by default. When the user comes back to the Switchloft window, the app tells WhatsApp that the account is online.
  ///
  /// In en, this message translates to:
  /// **'Show me online while Switchloft is focused'**
  String get settingsPrivacyOnlineOnFocus;

  /// Privacy section: one line under the two switches. It explains why they exist: anything the app asks WhatsApp makes the account look online for 90 seconds, and WhatsApp doesn't notify the phone meanwhile.
  ///
  /// In en, this message translates to:
  /// **'Any request to WhatsApp can show your account online for 90 seconds, and your phone gets no notifications while it\'s online.'**
  String get settingsPrivacyOnlineNote;

  /// Message at the bottom of the window when a privacy switch could not be stored. The switch goes back to what it was, because the app goes by the stored value.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t save this setting. Try again.'**
  String get settingsPrivacySaveFailed;

  /// Debug builds only: the button on the Inbox screen that opens the Phase 0 experiment pages (spikes). Removed with them by #73.
  ///
  /// In en, this message translates to:
  /// **'Spikes'**
  String get spikesEntry;

  /// Status line at the bottom of the window while the app's core (its engine, written in Rust) starts.
  ///
  /// In en, this message translates to:
  /// **'Core starting'**
  String get coreStarting;

  /// Status line at the bottom of the window once the app's core (its engine) has started: how many WAHA servers it knows.
  ///
  /// In en, this message translates to:
  /// **'Core ready · {count, plural, one{{count} server} other{{count} servers}}'**
  String coreReady(int count);

  /// Status line at the bottom of the window when the app's core (its engine) reports an error. The code and the message come from the core in English, for bug reports: keep them as they are.
  ///
  /// In en, this message translates to:
  /// **'Core error: {code} ({message})'**
  String coreError(String code, String message);

  /// Status line at the bottom of the window when the app's core (its engine) fails in a way it has no error code for. The error comes from the app in English.
  ///
  /// In en, this message translates to:
  /// **'Core error: {error}'**
  String coreErrorOther(String error);
}

class _AppLocalizationsDelegate
    extends LocalizationsDelegate<AppLocalizations> {
  const _AppLocalizationsDelegate();

  @override
  Future<AppLocalizations> load(Locale locale) {
    return SynchronousFuture<AppLocalizations>(lookupAppLocalizations(locale));
  }

  @override
  bool isSupported(Locale locale) =>
      <String>['ar', 'en'].contains(locale.languageCode);

  @override
  bool shouldReload(_AppLocalizationsDelegate old) => false;
}

AppLocalizations lookupAppLocalizations(Locale locale) {
  // Lookup logic when only language code is specified.
  switch (locale.languageCode) {
    case 'ar':
      return AppLocalizationsAr();
    case 'en':
      return AppLocalizationsEn();
  }

  throw FlutterError(
    'AppLocalizations.delegate failed to load unsupported locale "$locale". This is likely '
    'an issue with the localizations generation tool. Please file an issue '
    'on GitHub with a reproducible sample app and the gen-l10n configuration '
    'that was used.',
  );
}
