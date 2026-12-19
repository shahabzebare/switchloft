import 'package:material_ui/material_ui.dart';

import 'gen/app_localizations.dart';

export 'gen/app_localizations.dart';

// English and Arabic (spec M1-18, R1 to R3). The strings live in
// app/l10n/*.arb; `flutter pub get` writes AppLocalizations from them into
// gen/. Widgets read them with `context.l10n`.

/// The localizations of every MaterialApp in Switchloft: the app's strings,
/// then Material's, Cupertino's and the widgets' (text direction).
///
/// Not `AppLocalizations.localizationsDelegates`: gen-l10n fills that with
/// flutter_localizations' Material delegate, for the Material library that
/// moved into material_ui (Flutter 3.50). The app's widgets come from
/// material_ui, so they need its delegates, or they find no Material
/// strings in Arabic.
const List<LocalizationsDelegate<Object?>> appLocalizationsDelegates = [
  AppLocalizations.delegate,
  ...GlobalMaterialLocalizations.delegates,
];

/// The app's locale for the OS's preferred [locales], most preferred first:
/// Arabic when the first one is Arabic, else English (spec M1-18, R3).
///
/// It is `MaterialApp.localeListResolutionCallback`. With a language chosen,
/// MaterialApp asks it about that language alone.
Locale resolveAppLocale(
  List<Locale>? locales,
  Iterable<Locale> supportedLocales,
) => switch (locales) {
  [Locale(languageCode: 'ar'), ...] => const Locale('ar'),
  _ => const Locale('en'),
};

/// The app's strings, for widgets.
extension AppLocalizationsContext on BuildContext {
  /// The [AppLocalizations] of this context's locale.
  AppLocalizations get l10n => AppLocalizations.of(this);
}
