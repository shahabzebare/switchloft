import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

// Spec P0-09: AC6 (R1, R10). Runs with the app folder as the working
// directory, as `flutter test` does.

Iterable<File> dartFiles(String dir) =>
    Directory(dir)
        .listSync(recursive: true)
        .whereType<File>()
        .where((f) => f.path.endsWith('.dart'));

void main() {
  test('only format_spans.dart in core/text imports Flutter (R1)', () {
    final importers = [
      for (final file in dartFiles('lib/core/text'))
        if (RegExp(
          r'''^import\s+['"]package:flutter/''',
          multiLine: true,
        ).hasMatch(file.readAsStringSync()))
          file.uri.pathSegments.last,
    ];
    expect(importers, ['format_spans.dart']);
  });

  test('the four library files exist (R1)', () {
    for (final name in [
      'whatsapp_format.dart',
      'linkify.dart',
      'text_direction.dart',
      'format_spans.dart',
    ]) {
      expect(File('lib/core/text/$name').existsSync(), isTrue, reason: name);
    }
  });

  test('no code in lib/ uses intl direction guessing (R10)', () {
    final offenders = [
      for (final file in dartFiles('lib'))
        if (!file.path.contains('/src/rust/') &&
            RegExp(r'detectRtlDirectionality|estimateDirectionOfText')
                .hasMatch(file.readAsStringSync()))
          file.path,
    ];
    expect(offenders, isEmpty);
  });
}
