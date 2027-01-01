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

  /// Screen-reader label of the group details drawer, the panel at the end of the Inbox screen that shows a group's subject, description, settings and members.
  ///
  /// In en, this message translates to:
  /// **'Group details'**
  String get groupDrawerLabel;

  /// How many members a group has, under its name in the group details drawer.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, one{{count} member} other{{count} members}}'**
  String groupMembersCount(int count);

  /// Label of the row in the group details drawer that shows the group's invite link (a https://chat.whatsapp.com/… address).
  ///
  /// In en, this message translates to:
  /// **'Invite link'**
  String get groupInviteLink;

  /// A read-only fact in the group details drawer, shown when the group's settings let only its admins send messages.
  ///
  /// In en, this message translates to:
  /// **'Only admins can send messages'**
  String get groupOnlyAdminsSend;

  /// A read-only fact in the group details drawer, shown when the group's settings let only its admins add members.
  ///
  /// In en, this message translates to:
  /// **'Only admins can add members'**
  String get groupOnlyAdminsAdd;

  /// A read-only fact in the group details drawer, shown when the group's admins must approve each new member.
  ///
  /// In en, this message translates to:
  /// **'Admins approve new members'**
  String get groupAdminsApprove;

  /// Badge next to the member who created the group, in the group details drawer's member list.
  ///
  /// In en, this message translates to:
  /// **'Owner'**
  String get groupRoleOwner;

  /// Badge next to each admin of the group, in the group details drawer's member list.
  ///
  /// In en, this message translates to:
  /// **'Group admin'**
  String get groupRoleAdmin;

  /// Marker next to the member who is this WhatsApp account itself, in the group details drawer's member list.
  ///
  /// In en, this message translates to:
  /// **'You'**
  String get groupMemberYou;

  /// A member without a saved name, shown by the name they gave themselves, WhatsApp style, in the group details drawer's member list.
  ///
  /// In en, this message translates to:
  /// **'~{name}'**
  String groupMemberPushname(String name);

  /// A member whose name and phone number aren't known, shown by the last digits of their hidden WhatsApp id (LID), in the group details drawer's member list.
  ///
  /// In en, this message translates to:
  /// **'…{digits}'**
  String groupMemberShortLid(String digits);

  /// Tooltip of a member in the group details drawer who has no direct chat in this session: clicking them opens nothing.
  ///
  /// In en, this message translates to:
  /// **'No chat with them yet'**
  String get groupMemberNoChat;

  /// Screen-reader label of the member list in the group details drawer.
  ///
  /// In en, this message translates to:
  /// **'Members'**
  String get groupMembersLabel;

  /// Hint in the search field above the member list of the group details drawer: it filters by name or phone number.
  ///
  /// In en, this message translates to:
  /// **'Search members'**
  String get groupMembersSearch;

  /// Shown in the group details drawer's member list when the search matches nobody.
  ///
  /// In en, this message translates to:
  /// **'No members match'**
  String get groupMembersNoMatch;

  /// Shown in the group details drawer's member list when reading them from the local database failed.
  ///
  /// In en, this message translates to:
  /// **'The members couldn\'t be loaded.'**
  String get groupMembersLoadFailed;

  /// Screen-reader label of the spinner in the group details drawer while the group's details are fetched from the server for the first time.
  ///
  /// In en, this message translates to:
  /// **'Loading group details'**
  String get groupLoading;

  /// Shown in the group details drawer and at the bottom of the group's thread after this WhatsApp account left the group or was removed from it.
  ///
  /// In en, this message translates to:
  /// **'You\'re no longer a member'**
  String get groupNoLongerMember;

  /// Heading in the group details drawer when the server gave no details of the group and nothing is stored on this computer.
  ///
  /// In en, this message translates to:
  /// **'Group details unavailable'**
  String get groupUnavailable;

  /// The reason under 'Group details unavailable' when the WAHA server answered that it doesn't support reading the group (for example an engine with its group storage turned off).
  ///
  /// In en, this message translates to:
  /// **'This server or its WhatsApp engine doesn\'t provide them.'**
  String get groupUnavailableNotSupported;

  /// The reason under 'Group details unavailable' when the WAHA server isn't connected or didn't answer.
  ///
  /// In en, this message translates to:
  /// **'The server can\'t be reached right now.'**
  String get groupUnavailableNetwork;

  /// The reason under 'Group details unavailable' when the WAHA server failed; status is the HTTP status code.
  ///
  /// In en, this message translates to:
  /// **'The server answered with an error ({status}).'**
  String groupUnavailableServer(String status);

  /// The reason under 'Group details unavailable' when the WAHA server failed without an HTTP status.
  ///
  /// In en, this message translates to:
  /// **'The server answered with an error.'**
  String get groupUnavailableServerNoStatus;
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
