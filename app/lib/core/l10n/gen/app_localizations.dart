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

  /// Heading in the Inbox screen's thread area while no chat is open (spec M3-09).
  ///
  /// In en, this message translates to:
  /// **'No chat open'**
  String get inboxEmptyTitle;

  /// Line under the heading in the Inbox screen's thread area while no chat is open.
  ///
  /// In en, this message translates to:
  /// **'Choose a chat from the list to see it here.'**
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

  /// Button that opens the dialog to add a WAHA server: on the Servers screen, and on the Inbox and Servers screens while no server has been added.
  ///
  /// In en, this message translates to:
  /// **'Add server'**
  String get serversAddServer;

  /// Heading on the Servers and Inbox screens while no WAHA server has been added. A call to action, above the Add server button.
  ///
  /// In en, this message translates to:
  /// **'Add your first server'**
  String get serversAddFirstTitle;

  /// Line under the heading on the Servers and Inbox screens while no server has been added. Switchloft and WAHA are names: keep them in Latin letters. A session is one WhatsApp account connected through a WAHA server.
  ///
  /// In en, this message translates to:
  /// **'Switchloft shows the sessions and chats of the WAHA servers you add.'**
  String get serversAddFirstMessage;

  /// Shown beside the list of servers on the Servers screen until one server is selected.
  ///
  /// In en, this message translates to:
  /// **'Select a server to see its sessions.'**
  String get serversSelectHint;

  /// On a server's card on the Servers screen: how many sessions (WhatsApp accounts) the server has.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, one{{count} session} other{{count} sessions}}'**
  String serversSessionCount(int count);

  /// On a server's card, in place of the WAHA version while it isn't known yet.
  ///
  /// In en, this message translates to:
  /// **'Version unknown'**
  String get serversVersionUnknown;

  /// On a server's card, in place of the engine's name (such as GOWS or NOWEB) while it isn't known yet. The engine is the WhatsApp library the server runs.
  ///
  /// In en, this message translates to:
  /// **'Engine unknown'**
  String get serversEngineUnknown;

  /// Small warning badge on a server's card when the app reaches the server over plain http, so the API key and messages cross the network without encryption.
  ///
  /// In en, this message translates to:
  /// **'Not encrypted'**
  String get serversInsecureBadge;

  /// Tooltip of the Not encrypted badge on a server's card. The API key is the password the app uses to reach the WAHA server.
  ///
  /// In en, this message translates to:
  /// **'The API key and messages cross the network without encryption.'**
  String get serversInsecureTooltip;

  /// State of the app's live connection to a WAHA server, next to its status dot: it is open.
  ///
  /// In en, this message translates to:
  /// **'Connected'**
  String get serversConnectionConnected;

  /// State of the app's live connection to a WAHA server: it is opening for the first time.
  ///
  /// In en, this message translates to:
  /// **'Connecting'**
  String get serversConnectionConnecting;

  /// State of the app's live connection to a WAHA server: it dropped, and the app keeps trying to open it again.
  ///
  /// In en, this message translates to:
  /// **'Reconnecting'**
  String get serversConnectionReconnecting;

  /// State of the app's live connection to a WAHA server: the server refused the API key, so the user has to enter a new one.
  ///
  /// In en, this message translates to:
  /// **'Key rejected'**
  String get serversConnectionAuthFailed;

  /// State of the app's live connection to a WAHA server: this computer's keychain has no API key for the server, so the user has to enter it again.
  ///
  /// In en, this message translates to:
  /// **'Key missing'**
  String get serversConnectionKeyMissing;

  /// State of the app's live connection to a WAHA server: the API key is stored, but the keychain is locked or doesn't let the app read it.
  ///
  /// In en, this message translates to:
  /// **'Key can\'t be read'**
  String get serversConnectionKeyUnavailable;

  /// State of the app's live connection to a WAHA server: this version of the app can't use what it stored about the server.
  ///
  /// In en, this message translates to:
  /// **'Can\'t be used'**
  String get serversConnectionUnusable;

  /// State of the app's live connection to a WAHA server: nothing has tried to connect yet.
  ///
  /// In en, this message translates to:
  /// **'Not connected'**
  String get serversConnectionNotStarted;

  /// Tooltip of a server's status dot on the navigation rail. The name is the one the user gave the server; the state is one of the connection states, such as Connected.
  ///
  /// In en, this message translates to:
  /// **'Server {name}: {state}'**
  String serversRailDotTooltip(String name, String state);

  /// Status chip of a session (a WhatsApp account) on the Servers screen: it works.
  ///
  /// In en, this message translates to:
  /// **'Working'**
  String get serversSessionWorking;

  /// Status chip of a session on the Servers screen: it is starting, or connecting again. Shown with a spinner.
  ///
  /// In en, this message translates to:
  /// **'Starting'**
  String get serversSessionStarting;

  /// Status chip of a session on the Servers screen: it waits for the user, to scan a QR code or to confirm with a passkey.
  ///
  /// In en, this message translates to:
  /// **'Needs action'**
  String get serversSessionNeedsAction;

  /// Status chip of a session on the Servers screen: it failed, for example because it was logged out.
  ///
  /// In en, this message translates to:
  /// **'Failed'**
  String get serversSessionFailed;

  /// Status chip of a session on the Servers screen: it is stopped.
  ///
  /// In en, this message translates to:
  /// **'Stopped'**
  String get serversSessionStopped;

  /// Status chip of a session on the Servers screen: the server sent a status this version of the app doesn't know.
  ///
  /// In en, this message translates to:
  /// **'Unknown status'**
  String get serversSessionUnknown;

  /// Shown in place of the list of sessions when the selected server has none.
  ///
  /// In en, this message translates to:
  /// **'This server has no sessions yet.'**
  String get serversSessionsEmpty;

  /// Button on the Servers screen that opens the dialog to rename the selected server, change its URL or replace its API key.
  ///
  /// In en, this message translates to:
  /// **'Edit'**
  String get serversEdit;

  /// Button on the Servers screen that removes the selected server from this app, and the confirming button of the dialog that asks first.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get serversRemove;

  /// Title of the dialog that adds a WAHA server.
  ///
  /// In en, this message translates to:
  /// **'Add a server'**
  String get serversAddTitle;

  /// Label of the field for the WAHA server's address (URL), in the dialogs that add and edit a server.
  ///
  /// In en, this message translates to:
  /// **'Server URL'**
  String get serversUrlLabel;

  /// Hint inside the empty server URL field. The example is a web address: keep it as it is.
  ///
  /// In en, this message translates to:
  /// **'For example, {example}'**
  String serversUrlHint(String example);

  /// Label of the field for the WAHA server's API key: the password the app uses to reach the server. The text typed is hidden.
  ///
  /// In en, this message translates to:
  /// **'API key'**
  String get serversKeyLabel;

  /// Label of the optional field for a name the user gives the server, in the dialog that adds one. Without a name, the app uses the server's host.
  ///
  /// In en, this message translates to:
  /// **'Name (optional)'**
  String get serversNameLabel;

  /// Label of the field for the name of the one session that a session-scoped API key reaches. It appears in the add-server dialog when the server says the key works for one session only.
  ///
  /// In en, this message translates to:
  /// **'Session name'**
  String get serversSessionNameLabel;

  /// Error under the empty server URL field when the user tries to add or save the server.
  ///
  /// In en, this message translates to:
  /// **'Enter the server URL.'**
  String get serversUrlRequired;

  /// Error under the empty API key field when the user tries to add the server.
  ///
  /// In en, this message translates to:
  /// **'Enter the API key.'**
  String get serversKeyRequired;

  /// Error under the empty session name field when the user tries to add the server again with a session-scoped key.
  ///
  /// In en, this message translates to:
  /// **'Enter the session name.'**
  String get serversSessionNameRequired;

  /// Button of the add-server dialog that checks the server step by step, then adds it.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get serversAddSubmit;

  /// Warning under the server URL field when the URL starts with http:// and the host isn't this computer. The scheme is https, the encrypted kind of web address: keep it as it is.
  ///
  /// In en, this message translates to:
  /// **'This connection isn\'t encrypted: anyone on the network can read the API key and your messages. Use {scheme} unless you trust this network.'**
  String serversHttpWarning(String scheme);

  /// First step shown while a server is added: checking the URL and that WAHA answers there.
  ///
  /// In en, this message translates to:
  /// **'Reach the server'**
  String get serversStepReach;

  /// Second step shown while a server is added: checking the API key and reading the WAHA version.
  ///
  /// In en, this message translates to:
  /// **'Check the key and version'**
  String get serversStepKeyVersion;

  /// Third step shown while a server is added: reading which sessions (WhatsApp accounts) the key reaches.
  ///
  /// In en, this message translates to:
  /// **'List the sessions'**
  String get serversStepSessions;

  /// Fourth step shown while a server is added: storing the API key in this computer's keychain.
  ///
  /// In en, this message translates to:
  /// **'Save the key'**
  String get serversStepSaveKey;

  /// Last step shown while a server is added: opening the live connection to it.
  ///
  /// In en, this message translates to:
  /// **'Connect'**
  String get serversStepConnect;

  /// Read by screen readers for a step of adding a server that hasn't started yet.
  ///
  /// In en, this message translates to:
  /// **'Waiting'**
  String get serversStepPending;

  /// Read by screen readers for the step of adding a server that runs now.
  ///
  /// In en, this message translates to:
  /// **'In progress'**
  String get serversStepRunning;

  /// Read by screen readers for a step of adding a server that is done.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get serversStepDone;

  /// Read by screen readers for the step of adding a server that failed.
  ///
  /// In en, this message translates to:
  /// **'Failed'**
  String get serversStepFailed;

  /// Error in the server dialogs when the WAHA server refused the API key. The variable (WAHA_API_KEY) and the file name (.env) are code: keep them as they are.
  ///
  /// In en, this message translates to:
  /// **'The server rejected the API key. It is {variable} in the server\'s {file} file, or in its logs.'**
  String serversErrorWrongKey(String variable, String file);

  /// Error in the add-server dialog when the API key reaches one session only. A Session name field appears with it.
  ///
  /// In en, this message translates to:
  /// **'This key works for one session only. Enter the session\'s name, then try again.'**
  String get serversErrorNeedsSessionName;

  /// Error in the add-server dialog when the session-scoped API key doesn't reach a session with the name the user entered.
  ///
  /// In en, this message translates to:
  /// **'This key doesn\'t reach a session with this name. Check the session name.'**
  String get serversErrorScopedSessionNotFound;

  /// Error in the server dialogs when nothing answered at the URL: a wrong address, no network, or too slow. WAHA is a product name: keep it in Latin letters.
  ///
  /// In en, this message translates to:
  /// **'The server can\'t be reached. Check the URL and the network, and that WAHA is running.'**
  String get serversErrorUnreachable;

  /// Error in the server dialogs when the encrypted (TLS) connection to the server failed, for example because of its certificate.
  ///
  /// In en, this message translates to:
  /// **'The secure connection failed. Check the server\'s certificate and the URL.'**
  String get serversErrorTls;

  /// Error in the server dialogs when a web server answered at the URL, but not WAHA. The path is the part of the URL after the host, such as /waha.
  ///
  /// In en, this message translates to:
  /// **'Something answered at this URL, but it isn\'t WAHA. Check the URL and its path.'**
  String get serversErrorNotWaha;

  /// Error in the server dialogs when a server with this URL and key is already in the app.
  ///
  /// In en, this message translates to:
  /// **'This server is already added.'**
  String get serversErrorAlreadyAdded;

  /// Error in the edit-server dialog when the URL changed but this computer's keychain has no key to try it with. Replace key is the label of the key field in that dialog.
  ///
  /// In en, this message translates to:
  /// **'No API key is stored for this server. Enter it under Replace key.'**
  String get serversErrorKeyMissing;

  /// Error in the server dialogs for any other problem. The code comes from the app in English, for bug reports: keep it as it is.
  ///
  /// In en, this message translates to:
  /// **'Something went wrong ({code}).'**
  String serversErrorOther(String code);

  /// Under an error in the server dialogs: the id of the failed request in the WAHA server's log, for bug reports.
  ///
  /// In en, this message translates to:
  /// **'Trace id: {traceId}'**
  String serversErrorTraceId(String traceId);

  /// Title of the dialog that renames a server, changes its URL or replaces its API key.
  ///
  /// In en, this message translates to:
  /// **'Edit server'**
  String get serversEditTitle;

  /// Label of the server's name field in the edit-server dialog. Left empty, the app uses the server's host.
  ///
  /// In en, this message translates to:
  /// **'Name'**
  String get serversEditNameLabel;

  /// Label of the empty field in the edit-server dialog for a new API key. The stored key is never shown.
  ///
  /// In en, this message translates to:
  /// **'Replace key'**
  String get serversReplaceKeyLabel;

  /// Help under the Replace key field in the edit-server dialog.
  ///
  /// In en, this message translates to:
  /// **'Leave it empty to keep the stored key.'**
  String get serversReplaceKeyHelper;

  /// Button of the edit-server dialog that saves the changes.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get serversSave;

  /// Title of the dialog that asks before a server is removed from the app. The name is the one the user gave the server.
  ///
  /// In en, this message translates to:
  /// **'Remove {name}?'**
  String serversRemoveTitle(String name);

  /// Body of the dialog that asks before a server is removed: what removing deletes, and that nothing changes on the WAHA server itself.
  ///
  /// In en, this message translates to:
  /// **'This deletes the stored API key and the cached data of this server on this device. The WAHA server and its sessions don\'t change.'**
  String get serversRemoveMessage;

  /// Inbox filter chip: every chat that isn't archived, from the sessions picked (spec M3-09, R5).
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get inboxFilterAll;

  /// Inbox filter chip: only chats with unread messages.
  ///
  /// In en, this message translates to:
  /// **'Unread'**
  String get inboxFilterUnread;

  /// Inbox filter chip: only group chats.
  ///
  /// In en, this message translates to:
  /// **'Groups'**
  String get inboxFilterGroups;

  /// Inbox filter chip: only chats with a WhatsApp Business label. Hidden while no session has labels.
  ///
  /// In en, this message translates to:
  /// **'Labels'**
  String get inboxFilterLabels;

  /// Inbox filter chip: only archived chats.
  ///
  /// In en, this message translates to:
  /// **'Archived'**
  String get inboxFilterArchived;

  /// Read by screen readers: the row of filter chips above the chat list.
  ///
  /// In en, this message translates to:
  /// **'Filters'**
  String get inboxFiltersLabel;

  /// Read by screen readers: the row of session chips above the chat list, one per WhatsApp account; picking some shows only their chats.
  ///
  /// In en, this message translates to:
  /// **'Sessions'**
  String get inboxSessionsLabel;

  /// Read by screen readers: the list of chats on the Inbox screen. Up and Down move the selection, Enter opens the chat.
  ///
  /// In en, this message translates to:
  /// **'Chats'**
  String get inboxListLabel;

  /// Shown in the chat list when the filters picked list no chat.
  ///
  /// In en, this message translates to:
  /// **'No chats here'**
  String get inboxListEmpty;

  /// Shown in the chat list when its chats couldn't be read from the app's database.
  ///
  /// In en, this message translates to:
  /// **'The chats couldn\'t be loaded.'**
  String get inboxLoadFailed;

  /// Button under the chat list's error: reads the chats again.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get inboxRetry;

  /// The time of a chat's last message when it was sent yesterday, in the chat list (spec M3-09, R9).
  ///
  /// In en, this message translates to:
  /// **'Yesterday'**
  String get inboxYesterday;

  /// Read by screen readers: the @ badge of a chat whose unread messages mention the user.
  ///
  /// In en, this message translates to:
  /// **'You were mentioned'**
  String get inboxMentioned;

  /// Read by screen readers and shown as a tooltip: the icon of a muted chat in the chat list.
  ///
  /// In en, this message translates to:
  /// **'Muted'**
  String get inboxMuted;

  /// Chat list preview of a last message that its sender deleted for everyone.
  ///
  /// In en, this message translates to:
  /// **'This message was deleted'**
  String get previewDeleted;

  /// Chat list preview of a last message that the user deleted for everyone.
  ///
  /// In en, this message translates to:
  /// **'You deleted this message'**
  String get previewDeletedByYou;

  /// Chat list preview of a photo without a caption.
  ///
  /// In en, this message translates to:
  /// **'Photo'**
  String get previewPhoto;

  /// Chat list preview of a video without a caption.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get previewVideo;

  /// Chat list preview of a voice message.
  ///
  /// In en, this message translates to:
  /// **'Voice message'**
  String get previewVoice;

  /// Chat list preview of an audio file that isn't a voice message.
  ///
  /// In en, this message translates to:
  /// **'Audio'**
  String get previewAudio;

  /// Chat list preview of a file without a caption.
  ///
  /// In en, this message translates to:
  /// **'Document'**
  String get previewDocument;

  /// Chat list preview of a sticker.
  ///
  /// In en, this message translates to:
  /// **'Sticker'**
  String get previewSticker;

  /// Chat list preview of a shared location without a name.
  ///
  /// In en, this message translates to:
  /// **'Location'**
  String get previewLocation;

  /// Chat list preview of a shared contact card.
  ///
  /// In en, this message translates to:
  /// **'Contact'**
  String get previewContact;

  /// Chat list preview of a poll without a question.
  ///
  /// In en, this message translates to:
  /// **'Poll'**
  String get previewPoll;

  /// Chat list preview of a line the app writes itself, such as a member who joined a group, when it has no text of its own.
  ///
  /// In en, this message translates to:
  /// **'Chat update'**
  String get previewSystem;

  /// Chat list preview of a message this version of the app can't show.
  ///
  /// In en, this message translates to:
  /// **'Unsupported message'**
  String get previewUnknown;

  /// Tooltip of the button in the thread area's header that opens the chat's details drawer.
  ///
  /// In en, this message translates to:
  /// **'Show details'**
  String get inboxShowDetails;

  /// Tooltip of the button in the thread area's header that closes the chat's details drawer.
  ///
  /// In en, this message translates to:
  /// **'Hide details'**
  String get inboxHideDetails;

  /// Chat list preview of a last message the user sent: "You:" and the message's text or kind.
  ///
  /// In en, this message translates to:
  /// **'You: {text}'**
  String previewYou(String text);

  /// Chat list preview of a group's last message sent by someone else: their name, then the message's text or kind. Only the order and the separator are to translate.
  ///
  /// In en, this message translates to:
  /// **'{sender}: {text}'**
  String previewSender(String sender, String text);

  /// Read by screen readers: the unread badge of a chat in the chat list.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, one{{count} unread message} other{{count} unread messages}}'**
  String inboxUnread(int count);

  /// Screen reader label of the list of a chat's messages in the thread area.
  ///
  /// In en, this message translates to:
  /// **'Messages'**
  String get threadMessagesLabel;

  /// Shown in the thread area when the chat's messages couldn't be read from the app's database.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load the messages.'**
  String get threadLoadFailed;

  /// Button under threadLoadFailed, and on a failed page at an end of the thread: read the messages again.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get threadRetry;

  /// Shown in the thread area when the open chat has no messages.
  ///
  /// In en, this message translates to:
  /// **'No messages yet'**
  String get threadEmpty;

  /// Date separator between messages: the messages under it were sent today.
  ///
  /// In en, this message translates to:
  /// **'Today'**
  String get threadToday;

  /// Date separator between messages: the messages under it were sent yesterday.
  ///
  /// In en, this message translates to:
  /// **'Yesterday'**
  String get threadYesterday;

  /// The quoted message above a reply, when the quoted message is a photo, video, file or other media without text.
  ///
  /// In en, this message translates to:
  /// **'Media'**
  String get threadMedia;

  /// Tooltip of the calendar button in the thread's header: pick a day and show the chat's messages from that day.
  ///
  /// In en, this message translates to:
  /// **'Jump to a date'**
  String get threadJumpToDate;

  /// Screen reader label of the progress indicator shown while a jump to a date or a message looks for it, which can fetch older messages from the server.
  ///
  /// In en, this message translates to:
  /// **'Finding messages'**
  String get threadJumping;

  /// Short notice after a jump to a date when the chat has no message sent on or after that day.
  ///
  /// In en, this message translates to:
  /// **'No messages from {date} or later'**
  String threadNoMessagesFrom(String date);

  /// Short notice when the user wants to see a quoted message that the app never stored.
  ///
  /// In en, this message translates to:
  /// **'That message isn\'t on this computer'**
  String get threadNotCached;

  /// Short notice when a jump to a date or a message failed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t show those messages'**
  String get threadJumpFailed;

  /// Tooltip of the round button at the bottom of the thread that goes back to the chat's newest message.
  ///
  /// In en, this message translates to:
  /// **'Scroll to the newest message'**
  String get threadScrollToBottom;

  /// Screen reader label of the count on the scroll-to-bottom button: how many messages arrived while the user read older ones.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 new message} other{{count} new messages}}'**
  String threadNewMessages(int count);

  /// Settings › Storage: heading of the card that shows how much space the photos, videos, voice notes and documents saved on this computer use.
  ///
  /// In en, this message translates to:
  /// **'Media cache'**
  String get settingsStorageMediaCache;

  /// Settings › Storage: how much of its limit the media cache uses, for example "1.2 GB of 2 GB". Both are sizes formatted with the byteSize strings.
  ///
  /// In en, this message translates to:
  /// **'{used} of {limit}'**
  String settingsStorageUsage(String used, String limit);

  /// Settings › Storage: screen reader label of the bar that shows how full the media cache is.
  ///
  /// In en, this message translates to:
  /// **'The media cache uses {used} of {limit}'**
  String settingsStorageUsageLabel(String used, String limit);

  /// Settings › Storage: how many files the media cache holds, under its usage.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No files} =1{1 file} other{{count} files}}'**
  String settingsStorageFiles(int count);

  /// Settings › Storage: label of the menu that picks the most space the media cache may use.
  ///
  /// In en, this message translates to:
  /// **'Cache limit'**
  String get settingsStorageLimit;

  /// Settings › Storage: one line under the cache limit that says what happens when the cache is full.
  ///
  /// In en, this message translates to:
  /// **'When the cache is full, the files you haven\'t opened for the longest go first. They download again when you open them.'**
  String get settingsStorageLimitHint;

  /// Settings › Storage: the switch that downloads videos as soon as they arrive.
  ///
  /// In en, this message translates to:
  /// **'Download videos automatically'**
  String get settingsStorageAutoVideo;

  /// Settings › Storage: one line under the switch that downloads videos as soon as they arrive.
  ///
  /// In en, this message translates to:
  /// **'When this is off, a video downloads when you open it.'**
  String get settingsStorageAutoVideoHint;

  /// Settings › Storage: label of the size of the database, which holds the messages, chats and settings.
  ///
  /// In en, this message translates to:
  /// **'Database'**
  String get settingsStorageDatabase;

  /// Settings › Storage: one line under the database's size that says what it holds.
  ///
  /// In en, this message translates to:
  /// **'Your messages, chats and settings. Clearing the media cache never deletes them.'**
  String get settingsStorageDatabaseHint;

  /// Settings › Storage: label of the space Switchloft uses in all: the media cache and the database.
  ///
  /// In en, this message translates to:
  /// **'Total'**
  String get settingsStorageTotal;

  /// Settings › Storage: the button that deletes every file of the media cache, after a confirmation.
  ///
  /// In en, this message translates to:
  /// **'Clear media cache'**
  String get settingsStorageClear;

  /// Settings › Storage: title of the confirmation before the media cache is cleared.
  ///
  /// In en, this message translates to:
  /// **'Clear the media cache?'**
  String get settingsStorageClearTitle;

  /// Settings › Storage: the confirmation's text: what clearing the media cache deletes, and that messages stay.
  ///
  /// In en, this message translates to:
  /// **'This deletes the photos, videos, voice notes and documents saved on this computer. Your messages stay, and media downloads again when you open it.'**
  String get settingsStorageClearBody;

  /// Settings › Storage: the confirmation's button that clears the media cache.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get settingsStorageClearConfirm;

  /// Settings › Storage: the confirmation's button that keeps the media cache as it is.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get settingsStorageClearCancel;

  /// Settings › Storage: shown after the media cache was cleared: how much space it freed.
  ///
  /// In en, this message translates to:
  /// **'Freed {size}.'**
  String settingsStorageCleared(String size);

  /// Settings › Storage: shown after a clear when some files couldn't be deleted because another app has them open, as a viewer on Windows does.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 file is in use and wasn\'t deleted. Close it, then clear the cache again.} other{{count} files are in use and weren\'t deleted. Close them, then clear the cache again.}}'**
  String settingsStorageSkipped(int count);

  /// Settings › Storage: shown when clearing the media cache failed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t clear the media cache. Try again.'**
  String get settingsStorageClearFailed;

  /// Settings › Storage: shown in place of the section when its sizes can't be read.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t read how much space Switchloft uses.'**
  String get settingsStorageLoadFailed;

  /// Settings › Storage: the button that reads the sizes again after they couldn't be read.
  ///
  /// In en, this message translates to:
  /// **'Try again'**
  String get settingsStorageRetry;

  /// Settings › Storage: shown when the cache limit or the video switch couldn't be saved. The section shows the stored value again.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t save this setting. Try again.'**
  String get settingsStorageSaveFailed;

  /// A size in bytes, for example of the media cache. size is a number formatted for the language.
  ///
  /// In en, this message translates to:
  /// **'{size} B'**
  String byteSizeBytes(String size);

  /// A size in kilobytes (1,024 bytes each). size is a number formatted for the language, with at most one decimal.
  ///
  /// In en, this message translates to:
  /// **'{size} KB'**
  String byteSizeKilobytes(String size);

  /// A size in megabytes (1,024 KB each). size is a number formatted for the language, with at most one decimal.
  ///
  /// In en, this message translates to:
  /// **'{size} MB'**
  String byteSizeMegabytes(String size);

  /// A size in gigabytes (1,024 MB each). size is a number formatted for the language, with at most one decimal.
  ///
  /// In en, this message translates to:
  /// **'{size} GB'**
  String byteSizeGigabytes(String size);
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
