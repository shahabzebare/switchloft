// The left/right check (spec M1-18, R4 and AC3): tools/lint/check_directional.dart
// fails on every banned pattern in its fixture, allows the directional
// forms and `// rtl-ok: <reason>`, skips generated code, and passes on the
// app. Runs from app/ (flutter test's working folder).
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

import '../../../tools/lint/check_directional.dart';

const _fixtures = '../tools/lint/fixtures';

/// The lines of [path] that end with a `// banned` marker, with the rule
/// the marker names.
Map<int, String> _markedLines(String path) => {
  for (final (i, line) in File(path).readAsLinesSync().indexed)
    if (RegExp(r'// banned: (\S+)').firstMatch(line) case final match?)
      i + 1: match.group(1)!,
};

/// Writes [files] (path → source) into a new temporary folder.
Directory _tree(Map<String, String> files) {
  final root = Directory.systemTemp.createTempSync('check-directional-');
  addTearDown(() => root.deleteSync(recursive: true));
  for (final MapEntry(key: path, value: source) in files.entries) {
    File('${root.path}/$path')
      ..createSync(recursive: true)
      ..writeAsStringSync(source);
  }
  return root;
}

const _banned = '''
final a = EdgeInsets.only(left: 8);
''';

const _clean = '''
final a = EdgeInsetsDirectional.only(start: 8);
''';

void main() {
  test('every rule has an id and a reason, and the id is unique', () {
    expect(directionalRules, hasLength(greaterThanOrEqualTo(6)));
    final ids = {for (final rule in directionalRules) rule.id};
    expect(ids, hasLength(directionalRules.length));
    for (final rule in directionalRules) {
      expect(rule.reason, isNotEmpty, reason: rule.id);
    }
  });

  test('the fixture fails on each banned pattern, on its line (AC3)', () {
    const path = '$_fixtures/banned.dart';
    final expected = _markedLines(path);
    // One marker per rule at least, so every banned pattern is covered.
    expect(expected.values.toSet(), {
      for (final rule in directionalRules) rule.id,
    });
    final findings = checkSource(File(path).readAsStringSync(), path: path);
    expect({
      for (final finding in findings) finding.line: finding.rule.id,
    }, expected);
  });

  test('the directional forms and rtl-ok lines pass (R4)', () {
    const path = '$_fixtures/allowed.dart';
    final findings = checkSource(File(path).readAsStringSync(), path: path);
    expect(findings, isEmpty, reason: findings.join('\n'));
  });

  test('rtl-ok needs a reason (R4)', () {
    for (final line in [
      'final a = TextAlign.left; // rtl-ok:',
      'final a = TextAlign.left; // rtl-ok:   ',
      'final a = TextAlign.left; // rtl-ok because',
      'final a = TextAlign.left; // RTL-OK: shouting',
    ]) {
      expect(checkSource(line), hasLength(1), reason: line);
    }
    expect(
      checkSource('final a = TextAlign.left; // rtl-ok: a ruler, always LTR'),
      isEmpty,
    );
  });

  test('the check passes on the app (AC3)', () {
    final findings = checkTree('lib');
    expect(findings, isEmpty, reason: findings.join('\n'));
  });

  test('it skips src/rust and the generated l10n, and reads only .dart '
      'files (R4)', () {
    final root = _tree({
      'src/rust/api.dart': _banned,
      'core/l10n/gen/app_localizations.dart': _banned,
      'notes.md': _banned,
      'features/x/ui/clean.dart': _clean,
      'features/x/ui/bad.dart': _banned,
    });
    final findings = checkTree(root.path);
    expect(findings, hasLength(1));
    expect(
      findings.single.path.replaceAll(r'\', '/'),
      endsWith('features/x/ui/bad.dart'),
    );
    expect(findings.single.line, 1);
  });

  group('run (R4, R5)', () {
    test('exits 1 and names the line on a banned use', () {
      final out = StringBuffer();
      final root = _tree({'bad.dart': _banned});
      expect(run([root.path], out: out, err: StringBuffer()), 1);
      expect(out.toString(), contains('bad.dart:1:'));
      expect(out.toString(), contains('edge-insets-only'));
    });

    test('exits 0 on a clean tree', () {
      final root = _tree({'clean.dart': _clean});
      expect(run([root.path], out: StringBuffer(), err: StringBuffer()), 0);
    });

    test('exits 2 when the folder is missing', () {
      final err = StringBuffer();
      expect(
        run(['$_fixtures/does-not-exist'], out: StringBuffer(), err: err),
        2,
      );
      expect(err.toString(), isNotEmpty);
    });
  });
}
