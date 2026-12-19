import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'locale.g.dart';

/// The app's language: as the system is, English or Arabic (spec M1-18, R3).
enum AppLanguage {
  /// The OS's language: Arabic for an Arabic OS locale, else English.
  system(null),

  /// English.
  en(Locale('en')),

  /// Arabic, right to left.
  ar(Locale('ar'));

  const AppLanguage(this.locale);

  /// Its locale for `MaterialApp.locale`; none for [system].
  final Locale? locale;
}

/// The app's language (`localeProvider`), [AppLanguage.system] at start; #39
/// stores the choice.
@Riverpod(keepAlive: true)
class LocaleNotifier extends _$LocaleNotifier {
  @override
  AppLanguage build() => AppLanguage.system;

  /// Switches the app to [language].
  void set(AppLanguage language) => state = language;
}
