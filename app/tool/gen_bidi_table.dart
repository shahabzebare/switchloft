// Generates lib/core/text/text_direction_table.g.dart from the Unicode
// Character Database file DerivedBidiClass.txt (spec P0-09, R8).
//
// Usage, from app/:
//   curl -o /tmp/DerivedBidiClass.txt \
//     https://www.unicode.org/Public/18.0.0/ucd/extracted/DerivedBidiClass.txt
//   dart run tool/gen_bidi_table.dart /tmp/DerivedBidiClass.txt
//
// For another Unicode version, change the version in the URL. The generated
// file records the version and date it was made from.
library;

import 'dart:io';
import 'dart:typed_data';

const _output = 'lib/core/text/text_direction_table.g.dart';

void main(List<String> args) {
  if (args.length != 1) {
    stderr.writeln(
      'usage: dart run tool/gen_bidi_table.dart <path to DerivedBidiClass.txt>',
    );
    exitCode = 2;
    return;
  }
  final table = parseDerivedBidiClass(File(args.single).readAsStringSync());
  File(_output).writeAsStringSync(renderTable(table));
  stdout.writeln(
    'wrote $_output: Unicode ${table.version}, ${table.ranges.length} ranges',
  );
}

/// A run of code points whose bidi class is strong: L, or R and AL.
final class StrongRange {
  /// Creates a range from [start] to [end], inclusive.
  const StrongRange(this.start, this.end, {required this.rtl});

  /// First code point.
  final int start;

  /// Last code point, inclusive.
  final int end;

  /// True for R and AL, false for L.
  final bool rtl;

  @override
  bool operator ==(Object other) =>
      other is StrongRange &&
      other.start == start &&
      other.end == end &&
      other.rtl == rtl;

  @override
  int get hashCode => Object.hash(start, end, rtl);

  @override
  String toString() =>
      'StrongRange(0x${start.toRadixString(16)}, 0x${end.toRadixString(16)}, '
      '${rtl ? 'rtl' : 'ltr'})';
}

/// The parsed file: its Unicode version and date, and the strong ranges.
final class BidiTable {
  /// Creates a table.
  const BidiTable(this.version, this.date, this.ranges);

  /// Unicode version, for example `18.0.0`.
  final String version;

  /// The file's `Date:` line.
  final String date;

  /// Strong ranges, sorted, with neighbours of the same direction merged.
  final List<StrongRange> ranges;
}

const _maxCodePoint = 0x10FFFF;

// Per code point: not strong, L, or R/AL.
const _notStrong = 0;
const _ltr = 1;
const _rtl = 2;

int _direction(String bidiClass) => switch (bidiClass) {
  'L' || 'Left_To_Right' => _ltr,
  'R' || 'Right_To_Left' || 'AL' || 'Arabic_Letter' => _rtl,
  _ => _notStrong,
};

final _versionLine = RegExp(
  r'^# DerivedBidiClass-(\d+\.\d+\.\d+)\.txt\s*$',
  multiLine: true,
);
final _dateLine = RegExp(r'^# Date: (.+?)\s*$', multiLine: true);
final _missingLine = RegExp(
  r'^# @missing: ([0-9A-F]{4,6})\.\.([0-9A-F]{4,6}); (\w+)\s*$',
  multiLine: true,
);
final _dataLine = RegExp(
  r'^([0-9A-F]{4,6})(?:\.\.([0-9A-F]{4,6}))?\s*;\s*(\w+)',
  multiLine: true,
);

/// Parses DerivedBidiClass.txt.
///
/// Code points the file doesn't list take the defaults from its `@missing`
/// lines, applied in file order (later lines are more specific). The explicit
/// lines then override them. Only L, R and AL are kept.
BidiTable parseDerivedBidiClass(String source) {
  final version = _versionLine.firstMatch(source)?.group(1);
  if (version == null) {
    throw const FormatException(
      'not DerivedBidiClass.txt: no "# DerivedBidiClass-<version>.txt" line',
    );
  }
  final date = _dateLine.firstMatch(source)?.group(1) ?? '';

  final directions = Uint8List(_maxCodePoint + 1);
  void fill(String from, String? to, String bidiClass) {
    final start = int.parse(from, radix: 16);
    final end = to == null ? start : int.parse(to, radix: 16);
    if (end < start || end > _maxCodePoint) {
      throw FormatException('bad range $from..$to');
    }
    directions.fillRange(start, end + 1, _direction(bidiClass));
  }

  for (final m in _missingLine.allMatches(source)) {
    fill(m[1]!, m[2], m[3]!);
  }
  for (final m in _dataLine.allMatches(source)) {
    fill(m[1]!, m[2], m[3]!);
  }

  final ranges = <StrongRange>[];
  var runStart = -1;
  for (var cp = 0; cp <= _maxCodePoint + 1; cp++) {
    final direction = cp <= _maxCodePoint ? directions[cp] : _notStrong;
    if (runStart >= 0 && direction != directions[runStart]) {
      ranges.add(
        StrongRange(runStart, cp - 1, rtl: directions[runStart] == _rtl),
      );
      runStart = -1;
    }
    if (runStart < 0 && direction != _notStrong) runStart = cp;
  }
  return BidiTable(version, date, ranges);
}

/// Renders the Dart file for [table].
String renderTable(BidiTable table) {
  final out = StringBuffer()
    ..writeln('// GENERATED FILE. Do not edit by hand.')
    ..writeln('//')
    ..writeln('// Made by tool/gen_bidi_table.dart from the Unicode Character')
    ..writeln(
      '// Database file DerivedBidiClass-${table.version}.txt '
      '(Date: ${table.date}):',
    )
    ..writeln(
      '// https://www.unicode.org/Public/${table.version}/ucd/extracted/'
      'DerivedBidiClass.txt',
    )
    ..writeln(
      '// Unicode data © Unicode, Inc., under the Unicode License v3: see',
    )
    ..writeln('// UNICODE-LICENSE.txt next to this file.')
    ..writeln()
    ..writeln('/// The Unicode version of the bidi class data.')
    ..writeln("const String bidiUnicodeVersion = '${table.version}';")
    ..writeln()
    ..writeln(
      '/// Strong bidi ranges as triples: first code point, last code point, and',
    )
    ..writeln(
      '/// 1 for R or AL (right to left) or 0 for L (left to right). Sorted, with',
    )
    ..writeln('/// neighbouring ranges of the same direction merged.')
    ..writeln('// dart format off')
    ..writeln('const List<int> strongBidiRanges = <int>[');
  for (final range in table.ranges) {
    out.writeln(
      '  ${_hex(range.start)}, ${_hex(range.end)}, ${range.rtl ? 1 : 0},',
    );
  }
  out
    ..writeln('];')
    ..writeln('// dart format on');
  return out.toString();
}

String _hex(int value) =>
    '0x${value.toRadixString(16).toUpperCase().padLeft(4, '0')}';
