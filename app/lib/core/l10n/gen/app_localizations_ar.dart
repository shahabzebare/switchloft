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
  String get inboxEmptyTitle => 'لا توجد محادثات بعد';

  @override
  String get inboxEmptyMessage => 'ستظهر هنا المحادثات من جميع جلساتك.';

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
}
