// Fails on left/right-only layout code in the app (spec M1-18, R4; plan
// §5.5). Arabic is a launch language, so layout names start and end, not
// left and right: EdgeInsetsDirectional, AlignmentDirectional,
// PositionedDirectional, BorderRadiusDirectional, BorderDirectional and
// TextAlign.start or end. The rules are in [directionalRules].
//
// Usage, from the repo root (`just check-directional`, part of `just lint`):
//
//   dart tools/lint/check_directional.dart [folder]
//
// The folder is app/lib unless given. Below it, src/rust/ (the generated
// bridge) and core/l10n/gen/ (the generated strings) are skipped. Comments
// and strings never count.
//
// A use that must stay physical says why, in a comment on its line:
//
//   final origin = Alignment.topLeft; // rtl-ok: a painter's origin
//
// For a call over several lines, the comment may also sit on the line where
// the call starts.
//
// Exit code 0: nothing found. 1: each use is printed as `path:line:`.
// 2: the folder can't be read.
//
// A plain Dart script with no packages, on purpose: it gives the same answer
// on every OS, and needs no analyzer plugin.
library;

import 'dart:io';

/// One rule of the check.
final class DirectionalRule {
  /// A rule that bans [pattern] itself.
  DirectionalRule.name(this.id, this.reason, String pattern)
    : pattern = RegExp(pattern),
      sides = const {};

  /// A rule that bans a call to [pattern] with one of the named arguments
  /// in [sides], such as `left:`.
  DirectionalRule.call(this.id, this.reason, String pattern, this.sides)
    : pattern = RegExp(pattern);

  /// Its id, printed with each finding.
  final String id;

  /// What to use instead, printed with each finding.
  final String reason;

  /// What it looks for, in code without comments and strings. For a call,
  /// the pattern ends with the call's opening parenthesis.
  final RegExp pattern;

  /// For a call, the arguments that make it physical; empty for a name.
  final Set<String> sides;
}

/// Not after a letter, a digit, `_` or `$`: the start of a name.
const _start = r'(?<![\w$])';

/// The rules, in the order of the spec (M1-18, R4).
final List<DirectionalRule> directionalRules = [
  // Padding on one physical side. EdgeInsets.only(top:, bottom:) is fine.
  DirectionalRule.call(
    'edge-insets-only',
    'EdgeInsets.only with left or right: use '
        'EdgeInsetsDirectional.only(start:, end:)',
    '${_start}EdgeInsets\\.only\\s*\\(',
    {'left', 'right'},
  ),
  // Names its sides physically, even when both are equal.
  DirectionalRule.name(
    'edge-insets-ltrb',
    'EdgeInsets.fromLTRB: use EdgeInsetsDirectional.fromSTEB',
    '${_start}EdgeInsets\\.fromLTRB\\b',
  ),
  // The six alignments with a side. center, topCenter and the like are fine.
  DirectionalRule.name(
    'alignment-side',
    'an Alignment with left or right: use AlignmentDirectional '
        '(centerStart, topEnd, ...)',
    '${_start}Alignment\\.'
        '(centerLeft|centerRight|topLeft|topRight|bottomLeft|bottomRight)\\b',
  ),
  // Positioned and AnimatedPositioned with a physical side. Positioned.fill
  // and Positioned.directional are fine.
  DirectionalRule.call(
    'positioned-side',
    'Positioned with left or right: use PositionedDirectional(start:, end:)',
    '$_start(Animated)?Positioned\\s*\\(',
    {'left', 'right'},
  ),
  // Text pinned to a physical side.
  DirectionalRule.name(
    'text-align-side',
    'TextAlign.left or right: use TextAlign.start or TextAlign.end',
    '${_start}TextAlign\\.(left|right)\\b',
  ),
  // A rounded corner on one physical side.
  DirectionalRule.call(
    'border-radius-side',
    'BorderRadius.only with a left or right corner: use '
        'BorderRadiusDirectional.only(topStart:, bottomEnd:, ...)',
    '${_start}BorderRadius\\.only\\s*\\(',
    {'topLeft', 'topRight', 'bottomLeft', 'bottomRight'},
  ),
  // A border on one physical side. Border.all and Border(top:) are fine.
  DirectionalRule.call(
    'border-side',
    'Border with left or right: use BorderDirectional(start:, end:)',
    '${_start}Border\\s*\\(',
    {'left', 'right'},
  ),
];

/// An exception on a line: `// rtl-ok:` and a reason.
final _rtlOk = RegExp(r'//\s*rtl-ok:\s*\S');

/// One banned use.
final class Finding {
  /// A use of [rule] on [line] of [path], whose text is [text].
  const Finding(this.path, this.line, this.rule, this.text);

  /// The file.
  final String path;

  /// The line, from 1.
  final int line;

  /// The rule it breaks.
  final DirectionalRule rule;

  /// The line's text.
  final String text;

  @override
  String toString() =>
      '$path:$line: ${rule.id}: ${rule.reason}\n    ${text.trim()}';
}

/// The banned uses in [source], read from [path], one per line and rule, in
/// line order.
List<Finding> checkSource(String source, {String path = ''}) {
  final code = _codeOnly(source);
  final lines = source.split('\n');
  final starts = _lineStarts(source);
  int lineOf(int offset) {
    var low = 0;
    var high = starts.length - 1;
    while (low < high) {
      final mid = (low + high + 1) >> 1;
      if (starts[mid] <= offset) {
        low = mid;
      } else {
        high = mid - 1;
      }
    }
    return low + 1;
  }

  bool allowed(int line) => _rtlOk.hasMatch(lines[line - 1]);

  final found = <(int, DirectionalRule)>{};
  for (final rule in directionalRules) {
    for (final match in rule.pattern.allMatches(code)) {
      final line = lineOf(match.start);
      if (rule.sides.isEmpty) {
        if (!allowed(line)) found.add((line, rule));
        continue;
      }
      for (final side in _namedArguments(code, match.end)) {
        if (!rule.sides.contains(side.name)) continue;
        final sideLine = lineOf(side.offset);
        if (!allowed(sideLine) && !allowed(line)) found.add((sideLine, rule));
      }
    }
  }
  return [
    for (final (line, rule) in found)
      Finding(path, line, rule, lines[line - 1]),
  ]..sort((a, b) => a.line.compareTo(b.line));
}

/// The Dart files below [root] that the check reads, by path: all but those
/// in src/rust/ and core/l10n/gen/.
List<File> dartFilesBelow(String root) {
  final files = <File>[];
  for (final entity in Directory(root).listSync(recursive: true)) {
    if (entity is! File || !entity.path.endsWith('.dart')) continue;
    final relative = entity.path
        .substring(root.length)
        .replaceAll(r'\', '/')
        .replaceFirst(RegExp('^/+'), '');
    if (relative.startsWith('src/rust/')) continue;
    if (relative.startsWith('core/l10n/gen/')) continue;
    files.add(entity);
  }
  return files..sort((a, b) => a.path.compareTo(b.path));
}

/// The banned uses in the Dart files below [root] (see [dartFilesBelow]).
List<Finding> checkTree(String root) => [
  for (final file in dartFilesBelow(root))
    ...checkSource(file.readAsStringSync(), path: file.path),
];

/// Checks the folder in [args], app/lib if none, and prints what it finds to
/// [out]. Returns the exit code: 0, 1 or 2.
int run(List<String> args, {StringSink? out, StringSink? err}) {
  out ??= stdout;
  err ??= stderr;
  if (args.length > 1) {
    err.writeln('usage: dart tools/lint/check_directional.dart [folder]');
    return 2;
  }
  final root = args.isEmpty
      ? Platform.script.resolve('../../app/lib').toFilePath()
      : args.single;
  if (!Directory(root).existsSync()) {
    err.writeln('check_directional: no folder $root');
    return 2;
  }
  final List<File> files;
  final List<Finding> findings;
  try {
    files = dartFilesBelow(root);
    findings = checkTree(root);
  } on FileSystemException catch (error) {
    err.writeln('check_directional: $error');
    return 2;
  }
  findings.forEach(out.writeln);
  if (findings.isNotEmpty) {
    out.writeln(
      'check_directional: ${findings.length} left/right-only layout '
      'use(s). Use the directional form, or, if the side really is '
      'physical, end the line with `// rtl-ok: <reason>`.',
    );
    return 1;
  }
  out.writeln(
    'check_directional: no left/right-only layout in ${files.length} files '
    'below $root',
  );
  return 0;
}

void main(List<String> args) {
  exitCode = run(args);
}

/// The offset where each line of [source] starts.
List<int> _lineStarts(String source) => [
  0,
  for (var i = 0; i < source.length; i++)
    if (source.codeUnitAt(i) == 0x0A) i + 1,
];

/// [source] with comments and strings turned into spaces, line breaks kept,
/// so offsets and lines stay where they were.
String _codeOnly(String source) {
  final out = source.codeUnits.toList();
  void blank(int from, int to) {
    for (var i = from; i < to; i++) {
      if (out[i] != 0x0A) out[i] = 0x20;
    }
  }

  var i = 0;
  while (i < source.length) {
    final c = source[i];
    if (source.startsWith('//', i)) {
      final end = source.indexOf('\n', i);
      final stop = end < 0 ? source.length : end;
      blank(i, stop);
      i = stop;
    } else if (source.startsWith('/*', i)) {
      final stop = _skipBlockComment(source, i);
      blank(i, stop);
      i = stop;
    } else if (c == "'" || c == '"') {
      final raw = _isRaw(source, i);
      final stop = _skipString(source, i, raw: raw);
      blank(raw ? i - 1 : i, stop);
      i = stop;
    } else {
      i++;
    }
  }
  return String.fromCharCodes(out);
}

final _nameChar = RegExp(r'[\w$]');
final _nameStart = RegExp(r'[A-Za-z_$]');
final _name = RegExp(r'[\w$]+');
final _colon = RegExp(r'\s*:(?!:)');

bool _isNameChar(String c) => _nameChar.hasMatch(c);

/// Whether the quote at [quote] opens a raw string: `r'...'`.
bool _isRaw(String source, int quote) =>
    quote > 0 &&
    source[quote - 1] == 'r' &&
    (quote < 2 || !_isNameChar(source[quote - 2]));

/// The offset after the block comment at [start], nested ones included.
int _skipBlockComment(String source, int start) {
  var depth = 0;
  var i = start;
  while (i < source.length) {
    if (source.startsWith('/*', i)) {
      depth++;
      i += 2;
    } else if (source.startsWith('*/', i)) {
      depth--;
      i += 2;
      if (depth == 0) return i;
    } else {
      i++;
    }
  }
  return source.length;
}

/// The offset after the string literal whose opening quote is at [start].
/// An unclosed single-line string ends at its line's end.
int _skipString(String source, int start, {required bool raw}) {
  final quote = source[start];
  final close = source.startsWith(quote * 3, start) ? quote * 3 : quote;
  var i = start + close.length;
  while (i < source.length) {
    if (source.startsWith(close, i)) return i + close.length;
    final c = source[i];
    if (close.length == 1 && c == '\n') return i;
    if (!raw && c == r'\') {
      i += 2;
    } else if (!raw && source.startsWith(r'${', i)) {
      i = _skipInterpolation(source, i + 2);
    } else {
      i++;
    }
  }
  return source.length;
}

/// The offset after the `${...}` interpolation whose body starts at [start].
int _skipInterpolation(String source, int start) {
  var depth = 1;
  var i = start;
  while (i < source.length) {
    final c = source[i];
    if (c == "'" || c == '"') {
      i = _skipString(source, i, raw: _isRaw(source, i));
      continue;
    }
    if (c == '{') depth++;
    if (c == '}' && --depth == 0) return i + 1;
    i++;
  }
  return source.length;
}

/// The named arguments of the call whose arguments start at [start], just
/// after its opening parenthesis, in [code]: not those of calls inside it.
Iterable<({String name, int offset})> _namedArguments(
  String code,
  int start,
) sync* {
  var depth = 1;
  var i = start;
  while (i < code.length && depth > 0) {
    final c = code[i];
    if (c == '(' || c == '[' || c == '{') {
      depth++;
    } else if (c == ')' || c == ']' || c == '}') {
      depth--;
    } else if (depth == 1 &&
        _nameStart.hasMatch(c) &&
        (i == 0 || !_isNameChar(code[i - 1]))) {
      final name = _name.matchAsPrefix(code, i)!.group(0)!;
      if (_colon.matchAsPrefix(code, i + name.length) != null) {
        yield (name: name, offset: i);
      }
      i += name.length;
      continue;
    }
    i++;
  }
}
