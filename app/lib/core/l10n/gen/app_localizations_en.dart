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
  String get inboxEmptyTitle => 'No chat open';

  @override
  String get inboxEmptyMessage => 'Choose a chat from the list to see it here.';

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

  @override
  String get inboxFilterAll => 'All';

  @override
  String get inboxFilterUnread => 'Unread';

  @override
  String get inboxFilterGroups => 'Groups';

  @override
  String get inboxFilterLabels => 'Labels';

  @override
  String get inboxFilterArchived => 'Archived';

  @override
  String get inboxFiltersLabel => 'Filters';

  @override
  String get inboxSessionsLabel => 'Sessions';

  @override
  String get inboxListLabel => 'Chats';

  @override
  String get inboxListEmpty => 'No chats here';

  @override
  String get inboxLoadFailed => 'The chats couldn\'t be loaded.';

  @override
  String get inboxRetry => 'Try again';

  @override
  String get inboxYesterday => 'Yesterday';

  @override
  String get inboxMentioned => 'You were mentioned';

  @override
  String get inboxMuted => 'Muted';

  @override
  String get previewDeleted => 'This message was deleted';

  @override
  String get previewDeletedByYou => 'You deleted this message';

  @override
  String get previewPhoto => 'Photo';

  @override
  String get previewVideo => 'Video';

  @override
  String get previewVoice => 'Voice message';

  @override
  String get previewAudio => 'Audio';

  @override
  String get previewDocument => 'Document';

  @override
  String get previewSticker => 'Sticker';

  @override
  String get previewLocation => 'Location';

  @override
  String get previewContact => 'Contact';

  @override
  String get previewPoll => 'Poll';

  @override
  String get previewSystem => 'Chat update';

  @override
  String get previewUnknown => 'Unsupported message';

  @override
  String get inboxShowDetails => 'Show details';

  @override
  String get inboxHideDetails => 'Hide details';

  @override
  String previewYou(String text) {
    return 'You: $text';
  }

  @override
  String previewSender(String sender, String text) {
    return '$sender: $text';
  }

  @override
  String inboxUnread(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count unread messages',
      one: '$count unread message',
    );
    return '$_temp0';
  }

  @override
  String get threadMessagesLabel => 'Messages';

  @override
  String get threadLoadFailed => 'Couldn\'t load the messages.';

  @override
  String get threadRetry => 'Try again';

  @override
  String get threadEmpty => 'No messages yet';

  @override
  String get threadToday => 'Today';

  @override
  String get threadYesterday => 'Yesterday';

  @override
  String get threadMedia => 'Media';

  @override
  String get threadJumpToDate => 'Jump to a date';

  @override
  String get threadJumping => 'Finding messages';

  @override
  String threadNoMessagesFrom(String date) {
    return 'No messages from $date or later';
  }

  @override
  String get threadNotCached => 'That message isn\'t on this computer';

  @override
  String get threadJumpFailed => 'Couldn\'t show those messages';

  @override
  String get threadScrollToBottom => 'Scroll to the newest message';

  @override
  String threadNewMessages(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count new messages',
      one: '1 new message',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageMediaCache => 'Media cache';

  @override
  String settingsStorageUsage(String used, String limit) {
    return '$used of $limit';
  }

  @override
  String settingsStorageUsageLabel(String used, String limit) {
    return 'The media cache uses $used of $limit';
  }

  @override
  String settingsStorageFiles(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count files',
      one: '1 file',
      zero: 'No files',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageLimit => 'Cache limit';

  @override
  String get settingsStorageLimitHint =>
      'When the cache is full, the files you haven\'t opened for the longest go first. They download again when you open them.';

  @override
  String get settingsStorageAutoVideo => 'Download videos automatically';

  @override
  String get settingsStorageAutoVideoHint =>
      'When this is off, a video downloads when you open it.';

  @override
  String get settingsStorageDatabase => 'Database';

  @override
  String get settingsStorageDatabaseHint =>
      'Your messages, chats and settings. Clearing the media cache never deletes them.';

  @override
  String get settingsStorageTotal => 'Total';

  @override
  String get settingsStorageClear => 'Clear media cache';

  @override
  String get settingsStorageClearTitle => 'Clear the media cache?';

  @override
  String get settingsStorageClearBody =>
      'This deletes the photos, videos, voice notes and documents saved on this computer. Your messages stay, and media downloads again when you open it.';

  @override
  String get settingsStorageClearConfirm => 'Clear';

  @override
  String get settingsStorageClearCancel => 'Cancel';

  @override
  String settingsStorageCleared(String size) {
    return 'Freed $size.';
  }

  @override
  String settingsStorageSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count files are in use and weren\'t deleted. Close them, then clear the cache again.',
      one: '1 file is in use and wasn\'t deleted. Close it, then clear the cache again.',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageClearFailed =>
      'Couldn\'t clear the media cache. Try again.';

  @override
  String get settingsStorageLoadFailed =>
      'Couldn\'t read how much space Switchloft uses.';

  @override
  String get settingsStorageRetry => 'Try again';

  @override
  String get settingsStorageSaveFailed =>
      'Couldn\'t save this setting. Try again.';

  @override
  String byteSizeBytes(String size) {
    return '$size B';
  }

  @override
  String byteSizeKilobytes(String size) {
    return '$size KB';
  }

  @override
  String byteSizeMegabytes(String size) {
    return '$size MB';
  }

  @override
  String byteSizeGigabytes(String size) {
    return '$size GB';
  }

  @override
  String get groupDrawerLabel => 'Group details';

  @override
  String groupMembersCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count members',
      one: '$count member',
    );
    return '$_temp0';
  }

  @override
  String get groupInviteLink => 'Invite link';

  @override
  String get groupOnlyAdminsSend => 'Only admins can send messages';

  @override
  String get groupOnlyAdminsAdd => 'Only admins can add members';

  @override
  String get groupAdminsApprove => 'Admins approve new members';

  @override
  String get groupRoleOwner => 'Owner';

  @override
  String get groupRoleAdmin => 'Group admin';

  @override
  String get groupMemberYou => 'You';

  @override
  String groupMemberPushname(String name) {
    return '~$name';
  }

  @override
  String groupMemberShortLid(String digits) {
    return '…$digits';
  }

  @override
  String get groupMemberNoChat => 'No chat with them yet';

  @override
  String get groupMembersLabel => 'Members';

  @override
  String get groupMembersSearch => 'Search members';

  @override
  String get groupMembersNoMatch => 'No members match';

  @override
  String get groupMembersLoadFailed => 'The members couldn\'t be loaded.';

  @override
  String get groupLoading => 'Loading group details';

  @override
  String get groupNoLongerMember => 'You\'re no longer a member';

  @override
  String get groupUnavailable => 'Group details unavailable';

  @override
  String get groupUnavailableNotSupported =>
      'This server or its WhatsApp engine doesn\'t provide them.';

  @override
  String get groupUnavailableNetwork =>
      'The server can\'t be reached right now.';

  @override
  String groupUnavailableServer(String status) {
    return 'The server answered with an error ($status).';
  }

  @override
  String get groupUnavailableServerNoStatus =>
      'The server answered with an error.';
}
