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
  String get serversAddServer => 'إضافة خادم';

  @override
  String get serversAddFirstTitle => 'أضف خادمك الأول';

  @override
  String get serversAddFirstMessage =>
      'يعرض Switchloft جلسات ومحادثات خوادم WAHA التي تضيفها.';

  @override
  String get serversSelectHint => 'اختر خادمًا لعرض جلساته.';

  @override
  String serversSessionCount(int count) {
    String _temp0 = intl.Intl.pluralLogic(
      count,
      locale: localeName,
      other: '$count جلسة',
      many: '$count جلسة',
      few: '$count جلسات',
      two: 'جلستان',
      one: 'جلسة واحدة',
      zero: 'لا جلسات',
    );
    return '$_temp0';
  }

  @override
  String get serversVersionUnknown => 'الإصدار غير معروف';

  @override
  String get serversEngineUnknown => 'المحرك غير معروف';

  @override
  String get serversInsecureBadge => 'غير مشفّر';

  @override
  String get serversInsecureTooltip =>
      'يُرسَل مفتاح الواجهة البرمجية والرسائل عبر الشبكة دون تشفير.';

  @override
  String get serversConnectionConnected => 'متصل';

  @override
  String get serversConnectionConnecting => 'جارٍ الاتصال';

  @override
  String get serversConnectionReconnecting => 'جارٍ إعادة الاتصال';

  @override
  String get serversConnectionAuthFailed => 'رُفض المفتاح';

  @override
  String get serversConnectionKeyMissing => 'المفتاح مفقود';

  @override
  String get serversConnectionKeyUnavailable => 'تعذّرت قراءة المفتاح';

  @override
  String get serversConnectionUnusable => 'غير قابل للاستخدام';

  @override
  String get serversConnectionNotStarted => 'غير متصل';

  @override
  String serversRailDotTooltip(String name, String state) {
    return 'الخادم $name: $state';
  }

  @override
  String get serversSessionWorking => 'تعمل';

  @override
  String get serversSessionStarting => 'جارٍ التشغيل';

  @override
  String get serversSessionNeedsAction => 'تحتاج إلى إجراء';

  @override
  String get serversSessionFailed => 'فشلت';

  @override
  String get serversSessionStopped => 'متوقفة';

  @override
  String get serversSessionUnknown => 'حالة غير معروفة';

  @override
  String get serversSessionsEmpty => 'لا توجد جلسات على هذا الخادم بعد.';

  @override
  String get serversEdit => 'تعديل';

  @override
  String get serversRemove => 'إزالة';

  @override
  String get serversAddTitle => 'إضافة خادم';

  @override
  String get serversUrlLabel => 'عنوان الخادم';

  @override
  String serversUrlHint(String example) {
    return 'مثلًا: $example';
  }

  @override
  String get serversKeyLabel => 'مفتاح الواجهة البرمجية';

  @override
  String get serversNameLabel => 'الاسم (اختياري)';

  @override
  String get serversSessionNameLabel => 'اسم الجلسة';

  @override
  String get serversUrlRequired => 'أدخل عنوان الخادم.';

  @override
  String get serversKeyRequired => 'أدخل مفتاح الواجهة البرمجية.';

  @override
  String get serversSessionNameRequired => 'أدخل اسم الجلسة.';

  @override
  String get serversAddSubmit => 'إضافة';

  @override
  String serversHttpWarning(String scheme) {
    return 'هذا الاتصال غير مشفّر: يستطيع أي شخص على الشبكة قراءة مفتاح الواجهة البرمجية ورسائلك. استخدم $scheme ما لم تكن تثق بهذه الشبكة.';
  }

  @override
  String get serversStepReach => 'الوصول إلى الخادم';

  @override
  String get serversStepKeyVersion => 'التحقق من المفتاح والإصدار';

  @override
  String get serversStepSessions => 'جلب الجلسات';

  @override
  String get serversStepSaveKey => 'حفظ المفتاح';

  @override
  String get serversStepConnect => 'الاتصال';

  @override
  String get serversStepPending => 'في الانتظار';

  @override
  String get serversStepRunning => 'قيد التنفيذ';

  @override
  String get serversStepDone => 'تم';

  @override
  String get serversStepFailed => 'فشل';

  @override
  String serversErrorWrongKey(String variable, String file) {
    return 'رفض الخادم مفتاح الواجهة البرمجية. تجده في المتغيّر $variable في ملف $file على الخادم، أو في سجلاته.';
  }

  @override
  String get serversErrorNeedsSessionName =>
      'هذا المفتاح يعمل لجلسة واحدة فقط. أدخل اسم الجلسة، ثم حاول مرة أخرى.';

  @override
  String get serversErrorScopedSessionNotFound =>
      'لا يصل هذا المفتاح إلى جلسة بهذا الاسم. تحقّق من اسم الجلسة.';

  @override
  String get serversErrorUnreachable =>
      'تعذّر الوصول إلى الخادم. تحقّق من العنوان والشبكة، ومن أن WAHA يعمل.';

  @override
  String get serversErrorTls =>
      'فشل الاتصال الآمن. تحقّق من شهادة الخادم ومن العنوان.';

  @override
  String get serversErrorNotWaha =>
      'استجاب شيء على هذا العنوان، لكنه ليس WAHA. تحقّق من العنوان ومساره.';

  @override
  String get serversErrorAlreadyAdded => 'هذا الخادم مُضاف بالفعل.';

  @override
  String get serversErrorKeyMissing =>
      'لا يوجد مفتاح محفوظ لهذا الخادم. أدخله في حقل استبدال المفتاح.';

  @override
  String serversErrorOther(String code) {
    return 'حدث خطأ ($code).';
  }

  @override
  String serversErrorTraceId(String traceId) {
    return 'معرّف التتبع: $traceId';
  }

  @override
  String get serversEditTitle => 'تعديل الخادم';

  @override
  String get serversEditNameLabel => 'الاسم';

  @override
  String get serversReplaceKeyLabel => 'استبدال المفتاح';

  @override
  String get serversReplaceKeyHelper =>
      'اتركه فارغًا للإبقاء على المفتاح المحفوظ.';

  @override
  String get serversSave => 'حفظ';

  @override
  String serversRemoveTitle(String name) {
    return 'إزالة $name؟';
  }

  @override
  String get serversRemoveMessage =>
      'سيحذف هذا مفتاح الواجهة البرمجية المحفوظ والبيانات المخزّنة مؤقتًا لهذا الخادم على هذا الجهاز. لن يتغيّر خادم WAHA ولا جلساته.';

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
