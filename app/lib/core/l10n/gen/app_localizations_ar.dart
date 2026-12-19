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
  String get settingsEmptyMessage =>
      'ستظهر هنا إعدادات المظهر واللغة والإشعارات والخصوصية.';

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
