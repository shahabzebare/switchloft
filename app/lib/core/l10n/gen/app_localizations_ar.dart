// ignore: unused_import
import 'package:intl/intl.dart' as intl;

import 'app_localizations.dart';

// ignore_for_file: type=lint

/// The translations for Arabic (`ar`).
class AppLocalizationsAr extends AppLocalizations {
  AppLocalizationsAr([String locale = 'ar']) : super(locale);

  @override
  String get appName => 'Switchloft';

  @override
  String get tagline => 'كل جلساتك تحت سقف واحد.';

  @override
  String get navInbox => 'صندوق الوارد';

  @override
  String get navSessions => 'الجلسات';

  @override
  String get navServers => 'الخوادم';

  @override
  String get navSettings => 'الإعدادات';

  @override
  String get inboxEmptyTitle => 'لا توجد محادثة مفتوحة';

  @override
  String get inboxEmptyMessage => 'اختر محادثة من القائمة لتظهر هنا.';

  @override
  String get sessionsEmptyTitle => 'لا توجد جلسات بعد';

  @override
  String get sessionsEmptyMessage =>
      'ستظهر هنا الجلسات من جميع خوادمك، مجمّعةً حسب الخادم.';

  @override
  String get serversEmptyTitle => 'لا توجد خوادم بعد';

  @override
  String get serversEmptyMessage =>
      'ستظهر هنا خوادم WAHA التي تضيفها، مع حالة كلٍّ منها.';

  @override
  String get settingsTitle => 'الإعدادات';

  @override
  String get settingsSectionAppearance => 'المظهر';

  @override
  String get settingsSectionLanguage => 'اللغة';

  @override
  String get settingsSectionNotifications => 'الإشعارات';

  @override
  String get settingsSectionPrivacy => 'الخصوصية';

  @override
  String get settingsSectionStorage => 'التخزين';

  @override
  String get settingsSectionShortcuts => 'الاختصارات';

  @override
  String get settingsSectionAbout => 'حول التطبيق';

  @override
  String get settingsComingLater => 'سيتوفر هذا القسم في إصدار لاحق.';

  @override
  String get settingsThemeSystem => 'حسب النظام';

  @override
  String get settingsThemeLight => 'فاتح';

  @override
  String get settingsThemeDark => 'داكن';

  @override
  String get settingsLanguageSystem => 'حسب النظام';

  @override
  String get settingsLanguageEnglish => 'English';

  @override
  String get settingsLanguageArabic => 'العربية';

  @override
  String get settingsSaveFailed =>
      'تعذّر حفظ هذا الاختيار. سيبقى مطبّقًا حتى تُغلق Switchloft.';

  @override
  String settingsAboutAppVersion(String version) {
    return 'إصدار التطبيق: $version';
  }

  @override
  String settingsAboutCoreVersion(String version) {
    return 'إصدار النواة: $version';
  }

  @override
  String get settingsAboutVersionUnknown => 'غير معروف';

  @override
  String get settingsAboutLicenses => 'التراخيص';

  @override
  String get settingsAboutDisclaimer =>
      'Switchloft مشروع مستقل ومفتوح المصدر، وهو غير تابع لـ WhatsApp أو Meta أو devlike.pro، ولا تؤيده أو ترعاه أيٌّ منها. WhatsApp علامة تجارية لشركة Meta Platforms, Inc.‎';

  @override
  String get spikesEntry => 'التجارب الأولية';

  @override
  String get coreStarting => 'جارٍ تشغيل النواة';

  @override
  String coreReady(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count خادم',
      many: '$count خادمًا',
      few: '$count خوادم',
      two: 'خادمان',
      one: 'خادم واحد',
      zero: 'لا خوادم',
    );
    return 'النواة جاهزة · $_temp0';
  }

  @override
  String coreError(String code, String message) {
    return 'خطأ في النواة: $code ($message)';
  }

  @override
  String coreErrorOther(String error) {
    return 'خطأ في النواة: $error';
  }

  @override
  String get inboxFilterAll => 'الكل';

  @override
  String get inboxFilterUnread => 'غير المقروءة';

  @override
  String get inboxFilterGroups => 'المجموعات';

  @override
  String get inboxFilterLabels => 'التصنيفات';

  @override
  String get inboxFilterArchived => 'المؤرشفة';

  @override
  String get inboxFiltersLabel => 'عوامل التصفية';

  @override
  String get inboxSessionsLabel => 'الجلسات';

  @override
  String get inboxListLabel => 'المحادثات';

  @override
  String get inboxListEmpty => 'لا توجد محادثات هنا';

  @override
  String get inboxLoadFailed => 'تعذّر تحميل المحادثات.';

  @override
  String get inboxRetry => 'أعد المحاولة';

  @override
  String get inboxYesterday => 'أمس';

  @override
  String get inboxMentioned => 'تمت الإشارة إليك';

  @override
  String get inboxMuted => 'مكتومة';

  @override
  String get previewDeleted => 'حُذفت هذه الرسالة';

  @override
  String get previewDeletedByYou => 'لقد حذفت هذه الرسالة';

  @override
  String get previewPhoto => 'صورة';

  @override
  String get previewVideo => 'فيديو';

  @override
  String get previewVoice => 'رسالة صوتية';

  @override
  String get previewAudio => 'ملف صوتي';

  @override
  String get previewDocument => 'مستند';

  @override
  String get previewSticker => 'ملصق';

  @override
  String get previewLocation => 'موقع';

  @override
  String get previewContact => 'جهة اتصال';

  @override
  String get previewPoll => 'استطلاع';

  @override
  String get previewSystem => 'تحديث في المحادثة';

  @override
  String get previewUnknown => 'رسالة غير مدعومة';

  @override
  String get inboxShowDetails => 'إظهار التفاصيل';

  @override
  String get inboxHideDetails => 'إخفاء التفاصيل';

  @override
  String previewYou(String text) {
    return 'أنت: $text';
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
      other: '$count رسالة غير مقروءة',
      many: '$count رسالة غير مقروءة',
      few: '$count رسائل غير مقروءة',
      two: 'رسالتان غير مقروءتين',
      one: 'رسالة واحدة غير مقروءة',
      zero: 'لا رسائل غير مقروءة',
    );
    return '$_temp0';
  }

  @override
  String get threadMessagesLabel => 'الرسائل';

  @override
  String get threadLoadFailed => 'تعذّر تحميل الرسائل.';

  @override
  String get threadRetry => 'إعادة المحاولة';

  @override
  String get threadEmpty => 'لا رسائل بعد';

  @override
  String get threadToday => 'اليوم';

  @override
  String get threadYesterday => 'أمس';

  @override
  String get threadMedia => 'وسائط';

  @override
  String get threadJumpToDate => 'الانتقال إلى تاريخ';

  @override
  String get threadJumping => 'جارٍ البحث عن الرسائل';

  @override
  String threadNoMessagesFrom(String date) {
    return 'لا رسائل من $date أو بعده';
  }

  @override
  String get threadNotCached => 'هذه الرسالة غير محفوظة على هذا الجهاز';

  @override
  String get threadJumpFailed => 'تعذّر عرض هذه الرسائل';

  @override
  String get threadScrollToBottom => 'الانتقال إلى أحدث رسالة';

  @override
  String threadNewMessages(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count رسالة جديدة',
      many: '$count رسالة جديدة',
      few: '$count رسائل جديدة',
      two: 'رسالتان جديدتان',
      one: 'رسالة جديدة واحدة',
      zero: 'لا رسائل جديدة',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageMediaCache => 'ذاكرة الوسائط المؤقتة';

  @override
  String settingsStorageUsage(String used, String limit) {
    return '$used من $limit';
  }

  @override
  String settingsStorageUsageLabel(String used, String limit) {
    return 'تستخدم ذاكرة الوسائط المؤقتة $used من $limit';
  }

  @override
  String settingsStorageFiles(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count ملف',
      many: '$count ملفًا',
      few: '$count ملفات',
      two: 'ملفان',
      one: 'ملف واحد',
      zero: 'لا ملفات',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageLimit => 'حد الذاكرة المؤقتة';

  @override
  String get settingsStorageLimitHint =>
      'عندما تمتلئ الذاكرة المؤقتة، تُحذف أولًا الملفات التي لم تفتحها منذ أطول مدة، وتُنزَّل مرة أخرى عند فتحها.';

  @override
  String get settingsStorageAutoVideo => 'تنزيل الفيديو تلقائيًا';

  @override
  String get settingsStorageAutoVideoHint =>
      'عند إيقاف هذا الخيار، يُنزَّل الفيديو عند فتحه.';

  @override
  String get settingsStorageDatabase => 'قاعدة البيانات';

  @override
  String get settingsStorageDatabaseHint =>
      'رسائلك ودردشاتك وإعداداتك. لا يحذفها مسح ذاكرة الوسائط المؤقتة أبدًا.';

  @override
  String get settingsStorageTotal => 'المجموع';

  @override
  String get settingsStorageClear => 'مسح ذاكرة الوسائط المؤقتة';

  @override
  String get settingsStorageClearTitle => 'هل تريد مسح ذاكرة الوسائط المؤقتة؟';

  @override
  String get settingsStorageClearBody =>
      'سيؤدي هذا إلى حذف الصور والفيديو والرسائل الصوتية والمستندات المحفوظة على هذا الجهاز. تبقى رسائلك، وتُنزَّل الوسائط مرة أخرى عند فتحها.';

  @override
  String get settingsStorageClearConfirm => 'مسح';

  @override
  String get settingsStorageClearCancel => 'إلغاء';

  @override
  String settingsStorageCleared(String size) {
    return 'تم تحرير $size.';
  }

  @override
  String settingsStorageSkipped(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other:
          '$count ملف قيد الاستخدام ولم تُحذف. أغلقها، ثم امسح الذاكرة المؤقتة مرة أخرى.',
      many:
          '$count ملفًا قيد الاستخدام ولم تُحذف. أغلقها، ثم امسح الذاكرة المؤقتة مرة أخرى.',
      few:
          '$count ملفات قيد الاستخدام ولم تُحذف. أغلقها، ثم امسح الذاكرة المؤقتة مرة أخرى.',
      two: 'ملفان قيد الاستخدام ولم يُحذفا. أغلقهما، ثم امسح الذاكرة المؤقتة مرة أخرى.',
      one: 'ملف واحد قيد الاستخدام ولم يُحذف. أغلقه، ثم امسح الذاكرة المؤقتة مرة أخرى.',
      zero: 'لا ملفات قيد الاستخدام.',
    );
    return '$_temp0';
  }

  @override
  String get settingsStorageClearFailed =>
      'تعذّر مسح ذاكرة الوسائط المؤقتة. حاول مرة أخرى.';

  @override
  String get settingsStorageLoadFailed =>
      'تعذّرت معرفة المساحة التي يستخدمها Switchloft.';

  @override
  String get settingsStorageRetry => 'حاول مرة أخرى';

  @override
  String get settingsStorageSaveFailed =>
      'تعذّر حفظ هذا الإعداد. حاول مرة أخرى.';

  @override
  String byteSizeBytes(String size) {
    return '$size بايت';
  }

  @override
  String byteSizeKilobytes(String size) {
    return '$size كيلوبايت';
  }

  @override
  String byteSizeMegabytes(String size) {
    return '$size ميغابايت';
  }

  @override
  String byteSizeGigabytes(String size) {
    return '$size غيغابايت';
  }

  @override
  String get groupDrawerLabel => 'تفاصيل المجموعة';

  @override
  String groupMembersCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count عضو',
      many: '$count عضوًا',
      few: '$count أعضاء',
      two: 'عضوان',
      one: 'عضو واحد',
      zero: 'لا أعضاء',
    );
    return '$_temp0';
  }

  @override
  String get groupInviteLink => 'رابط الدعوة';

  @override
  String get groupOnlyAdminsSend => 'المشرفون فقط يمكنهم إرسال الرسائل';

  @override
  String get groupOnlyAdminsAdd => 'المشرفون فقط يمكنهم إضافة أعضاء';

  @override
  String get groupAdminsApprove => 'المشرفون يوافقون على الأعضاء الجدد';

  @override
  String get groupRoleOwner => 'المالك';

  @override
  String get groupRoleAdmin => 'مشرف المجموعة';

  @override
  String get groupMemberYou => 'أنت';

  @override
  String groupMemberPushname(String name) {
    return '~$name';
  }

  @override
  String groupMemberShortLid(String digits) {
    return '…$digits';
  }

  @override
  String get groupMemberNoChat => 'لا توجد محادثة معه بعد';

  @override
  String get groupMembersLabel => 'الأعضاء';

  @override
  String get groupMembersSearch => 'البحث في الأعضاء';

  @override
  String get groupMembersNoMatch => 'لا يوجد أعضاء مطابقون';

  @override
  String get groupMembersLoadFailed => 'تعذّر تحميل الأعضاء.';

  @override
  String get groupLoading => 'جارٍ تحميل تفاصيل المجموعة';

  @override
  String get groupNoLongerMember => 'لم تعد عضوًا في هذه المجموعة';

  @override
  String get groupUnavailable => 'تفاصيل المجموعة غير متاحة';

  @override
  String get groupUnavailableNotSupported =>
      'هذا الخادم أو محرّك واتساب الذي يستخدمه لا يوفّرها.';

  @override
  String get groupUnavailableNetwork => 'لا يمكن الوصول إلى الخادم الآن.';

  @override
  String groupUnavailableServer(String status) {
    return 'ردّ الخادم بخطأ ($status).';
  }

  @override
  String get groupUnavailableServerNoStatus => 'ردّ الخادم بخطأ.';
}
