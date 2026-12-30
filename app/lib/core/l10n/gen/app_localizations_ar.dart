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
  String get settingsPrivacyKeepPhoneNotifications => 'إبقاء إشعارات الهاتف';

  @override
  String get settingsPrivacyOnlineOnFocus =>
      'إظهاري متصلًا ما دامت نافذة Switchloft نشطة';

  @override
  String get settingsPrivacyOnlineNote =>
      'قد يُظهر أي طلب إلى WhatsApp حسابك متصلًا لمدة 90 ثانية، ولا تصل إلى هاتفك أي إشعارات ما دام متصلًا.';

  @override
  String get settingsPrivacySaveFailed =>
      'تعذّر حفظ هذا الإعداد. حاول مرة أخرى.';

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
}
