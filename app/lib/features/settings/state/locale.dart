import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../data/settings_repository.dart';
import 'startup_settings.dart';

part 'locale.g.dart';

/// The app's language: as the system is, English or Arabic (spec M1-18, R3).
enum AppLanguage {
  /// The OS's language: Arabic for an Arabic OS locale, else English.
  system(null, 'system'),

  /// English.
  en(Locale('en'), 'en'),

  /// Arabic, right to left.
  ar(Locale('ar'), 'ar');

  const AppLanguage(this.locale, this.stored);

  /// Its locale for `MaterialApp.locale`; none for [system].
  final Locale? locale;

  /// What `language` holds for it (spec M1-19, R3).
  final String stored;

  /// The language that a stored `language` value means: [system] for one
  /// that is missing or unknown (spec M1-19, R4).
  static AppLanguage fromStored(Object? value) => values.firstWhere(
    (language) => language.stored == value,
    orElse: () => system,
  );
}

/// The app's language (`localeProvider`). It starts with the stored language
/// (spec M1-19, R4).
@Riverpod(keepAlive: true)
class LocaleNotifier extends _$LocaleNotifier {
  @override
  AppLanguage build() => ref.watch(startupSettingsProvider).language;

  /// Switches the app to [language] for this run, without storing it. The
  /// user's choice goes through [choose].
  void set(AppLanguage language) => state = language;

  /// The user's choice (spec M1-19, R3): switches the app to [language] at
  /// once, then stores it as `language`. Throws the core's `BridgeError`
  /// when it can't be stored; the app keeps [language] until it quits.
  Future<void> choose(AppLanguage language) {
    state = language;
    return ref
        .read(settingsRepositoryProvider)
        .write(SettingKeys.language, language.stored);
  }
}
