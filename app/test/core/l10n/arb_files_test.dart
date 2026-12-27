// The ARB files (spec M1-18, R1, R2 and AC1): the same keys in English and
// Arabic, a description for every string, the same placeholders, and
// "Switchloft" untranslated. Runs from app/ (flutter test's working folder).
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/window.dart';

/// The ARB files, by locale.
const _files = {'en': 'l10n/app_en.arb', 'ar': 'l10n/app_ar.arb'};

Map<String, Object?> _read(String path) =>
    (jsonDecode(File(path).readAsStringSync()) as Map).cast<String, Object?>();

/// The message keys of [arb]: every key but the `@` ones.
Set<String> _messages(Map<String, Object?> arb) =>
    arb.keys.where((key) => !key.startsWith('@')).toSet();

/// The `{name}` placeholders in [message], plural and select names included.
Set<String> _placeholders(String message) => {
  for (final match in RegExp(r'\{(\w+)[,}]').allMatches(message))
    match.group(1)!,
};

void main() {
  final arbs = {
    for (final MapEntry(key: locale, value: path) in _files.entries)
      locale: _read(path),
  };
  final template = arbs['en']!;

  test('app_en.arb and app_ar.arb have the same keys (AC1)', () {
    expect(_messages(template), isNotEmpty);
    for (final MapEntry(key: locale, value: arb) in arbs.entries) {
      expect(arb['@@locale'], locale);
      expect(
        _messages(arb),
        _messages(template),
        reason: '${_files[locale]} has other keys than the template',
      );
    }
  });

  test('every string in the template has a description (R1)', () {
    for (final key in _messages(template)) {
      final meta = template['@$key'];
      expect(meta, isA<Map<String, Object?>>(), reason: '@$key is missing');
      final description = (meta! as Map)['description'];
      expect(description, isA<String>(), reason: '@$key has no description');
      expect((description! as String).trim(), isNotEmpty, reason: key);
    }
  });

  test('a translation has the placeholders of the template', () {
    for (final MapEntry(key: locale, value: arb) in arbs.entries) {
      for (final key in _messages(template)) {
        if (arb[key] is! String) continue;
        expect(
          _placeholders(arb[key]! as String),
          _placeholders(template[key]! as String),
          reason: '$key in $locale',
        );
      }
    }
  });

  test('"Switchloft" is never translated (R2)', () {
    for (final MapEntry(key: locale, value: arb) in arbs.entries) {
      expect(arb['appName'], 'Switchloft', reason: locale);
      for (final key in _messages(template)) {
        if ((template[key]! as String).contains('Switchloft')) {
          expect(arb[key], contains('Switchloft'), reason: '$key in $locale');
        }
      }
    }
    expect(kWindowTitle, template['appName']);
  });

  test('the generated class has English first, then Arabic (R1)', () {
    expect(AppLocalizations.supportedLocales, const [
      Locale('en'),
      Locale('ar'),
    ]);
    expect(
      lookupAppLocalizations(const Locale('ar')).localeName,
      'ar',
      reason: 'gen-l10n wrote the Arabic class',
    );
  });

  test('each language is named in its own language, in every file '
      '(M1-19, R3)', () {
    for (final MapEntry(key: locale, value: arb) in arbs.entries) {
      expect(arb['settingsLanguageEnglish'], 'English', reason: locale);
      expect(arb['settingsLanguageArabic'], 'العربية', reason: locale);
    }
  });

  test(
    'the Arabic disclaimer keeps the names in Latin letters (M1-19, R6)',
    () {
      final disclaimer = arbs['ar']!['settingsAboutDisclaimer']! as String;
      for (final name in [
        'Switchloft',
        'WhatsApp',
        'Meta',
        'devlike.pro',
        'Meta Platforms, Inc.',
      ]) {
        expect(disclaimer, contains(name));
      }
      // A left-to-right mark keeps the closing period on "Inc." in a
      // right-to-left paragraph; without it, the period goes to the far left.
      expect(disclaimer, endsWith('Meta Platforms, Inc.\u200e'));
    },
  );

  test('the Arabic strings are Arabic (R2)', () {
    // Each Arabic string, without its placeholders and the names kept in
    // Latin letters, has no Latin letter left: it was translated. The
    // names in the disclaimer stay as they are (M1-19, R6), and English is
    // named in English (M1-19, R3).
    const kept = [
      'Switchloft',
      'WAHA',
      'WhatsApp',
      'Meta Platforms, Inc.',
      'Meta',
      'devlike.pro',
    ];
    const untranslated = {'appName', 'settingsLanguageEnglish'};
    final ar = arbs['ar']!;
    for (final key in _messages(template)) {
      if (untranslated.contains(key)) continue;
      // A pattern with no words, such as "{sender}: {text}" (spec M3-09,
      // R4), has only its order and separator to translate.
      final words = (template[key]! as String).replaceAll(
        RegExp(r'\{\w+\}'),
        '',
      );
      if (!words.contains(RegExp('[A-Za-z]'))) continue;
      var text = (ar[key] as String?) ?? '';
      text = text.replaceAll(RegExp(r'\{\w+\}'), '');
      text = text.replaceAll(RegExp(r'\{\w+, (plural|select),'), '');
      text = text.replaceAll(RegExp(r'\b(zero|one|two|few|many|other)\{'), '');
      for (final name in kept) {
        text = text.replaceAll(name, '');
      }
      expect(text, isNot(matches(RegExp('[A-Za-z]'))), reason: key);
      expect(text, matches(RegExp('[\u0600-\u06FF]')), reason: key);
    }
  });
}
