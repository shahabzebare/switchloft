// Host side of the spike runs (`flutter drive`, specs P0-10 to P0-12). The
// app runs sandboxed, so it sends its results here, and this writes them:
// - `frame_report`: into docs/spikes/P0-10-thread.md, between the
//   frame-timings markers, with the machine and display it ran on;
// - `jump_report`: into docs/spikes/P0-11-jump.md, between the
//   jump-timings markers;
// - `selection_report`: into docs/spikes/P0-12-selection.md, between the
//   selection-results markers;
// - `screenshots`: PNGs into app/build/spike-screenshots/;
// - `inbox_frame_report`: the inbox's frame timings (spec M3-09, AC5),
//   printed and written to app/build/inbox-perf/frame-report.md, for the
//   pull request;
// - `recordings`: frames with their times, made into GIFs in
//   app/build/spike-recordings/ with ffmpeg.
import 'dart:convert';
import 'dart:io';

import 'package:integration_test/integration_test_driver.dart';

const _report = '../docs/spikes/P0-10-thread.md';
const _begin = '<!-- frame-timings:begin -->';
const _end = '<!-- frame-timings:end -->';

const _jumpReport = '../docs/spikes/P0-11-jump.md';
const _jumpBegin = '<!-- jump-timings:begin -->';
const _jumpEnd = '<!-- jump-timings:end -->';

const _selectionReport = '../docs/spikes/P0-12-selection.md';
const _selectionBegin = '<!-- selection-results:begin -->';
const _selectionEnd = '<!-- selection-results:end -->';

Future<void> main() => integrationDriver(
  responseDataCallback: (data) async {
    if (data == null) return;
    if (data['screenshots'] case final Map<String, dynamic> shots) {
      final dir = Directory('build/spike-screenshots')
        ..createSync(recursive: true);
      for (final MapEntry(:key, :value) in shots.entries) {
        File('${dir.path}/$key.png')
            .writeAsBytesSync(base64Decode(value as String));
      }
      stdout.writeln(
        'Wrote ${shots.length} screenshots to ${dir.absolute.path}',
      );
    }
    if (data['frame_report'] case final String table) {
      await _writeReport(table, data);
    }
    if (data['inbox_frame_report'] case final String table) {
      await _writeInboxReport(table, data);
    }
    if (data['jump_report'] case final String table) {
      await _writeJumpReport(table, data);
    }
    if (data['selection_report'] case final String table) {
      await _writeSelectionReport(table, data);
    }
    if (data['recordings'] case final Map<String, dynamic> recordings) {
      for (final MapEntry(:key, :value) in recordings.entries) {
        await _writeGif(key, (value as List).cast<Map<String, dynamic>>());
      }
    }
  },
);

/// Writes the frames of one recording, then makes a GIF that plays them in
/// real time: each frame lasts until the next one was captured.
Future<void> _writeGif(String name, List<Map<String, dynamic>> frames) async {
  final dir = Directory('build/spike-recordings/$name');
  if (dir.existsSync()) dir.deleteSync(recursive: true);
  dir.createSync(recursive: true);
  final list = StringBuffer();
  for (var i = 0; i < frames.length; i++) {
    final file = 'frame-${i.toString().padLeft(4, '0')}.png';
    File('${dir.path}/$file')
        .writeAsBytesSync(base64Decode(frames[i]['png'] as String));
    final ms = frames[i]['ms'] as int;
    final next = i + 1 < frames.length ? frames[i + 1]['ms'] as int : ms + 50;
    list
      ..writeln("file '$file'")
      ..writeln('duration ${((next - ms) / 1000).toStringAsFixed(3)}');
  }
  // The concat format needs the last file again, without a duration.
  list.writeln(
    "file 'frame-${(frames.length - 1).toString().padLeft(4, '0')}.png'",
  );
  File('${dir.path}/frames.txt').writeAsStringSync(list.toString());
  final gif = File('build/spike-recordings/$name.gif').absolute.path;
  final result = await Process.run('ffmpeg', [
    '-y',
    '-loglevel',
    'error',
    '-f',
    'concat',
    '-safe',
    '0',
    '-i',
    'frames.txt',
    '-vf',
    'fps=20,split[a][b];[a]palettegen=max_colors=128[p];'
        '[b][p]paletteuse=dither=bayer:bayer_scale=4',
    '-loop',
    '0',
    gif,
  ], workingDirectory: dir.path);
  if (result.exitCode != 0) {
    stderr.writeln('ffmpeg failed for $name: ${result.stderr}');
    return;
  }
  final seconds = (frames.last['ms'] as int) / 1000;
  stdout.writeln(
    'Wrote $gif (${frames.length} frames over '
    '${seconds.toStringAsFixed(1)} s)',
  );
}

Future<String> _run(String command, List<String> args) async {
  try {
    final result = await Process.run(command, args);
    return (result.stdout as String).trim();
  } on ProcessException {
    return 'unknown';
  }
}

Future<({String machine, String os, String commit})> _host() async {
  final macOS = Platform.isMacOS;
  return (
    machine: macOS
        ? '${await _run('sysctl', ['-n', 'hw.model'])}, '
              '${await _run('sysctl', ['-n', 'machdep.cpu.brand_string'])}'
        : Platform.localHostname,
    os: macOS
        ? 'macOS ${await _run('sw_vers', ['-productVersion'])}'
        : Platform.operatingSystemVersion,
    commit: await _run('git', ['rev-parse', '--short', 'HEAD']),
  );
}

/// Replaces the text from [begin] to [end] in [path] with [lines].
void _replaceSection(
  String path,
  String begin,
  String end,
  List<String> lines,
) {
  final file = File(path);
  final text = file.readAsStringSync();
  final from = text.indexOf(begin);
  final to = text.indexOf(end);
  if (from < 0 || to < from) {
    throw StateError('$path has no $begin … $end markers');
  }
  file.writeAsStringSync(
    text.replaceRange(from, to + end.length, [begin, ...lines, end].join('\n')),
  );
  stdout.writeln('Wrote the frame timings to ${file.absolute.path}');
}

Future<void> _writeSelectionReport(
  String table,
  Map<String, dynamic> data,
) async {
  final host = await _host();
  _replaceSection(_selectionReport, _selectionBegin, _selectionEnd, [
    '',
    '- Machine: ${host.machine}',
    '- OS: ${host.os}',
    '- Display refresh rate: ${(data['refresh_rate'] as num).round()} Hz',
    '- Window: ${data['window']}',
    '- Build: profile (`just spike-selection`), commit ${host.commit}, '
        '${_today()}',
    '',
    table,
    '',
  ]);
}

String _today() => DateTime.now().toUtc().toIso8601String().substring(0, 10);

/// The inbox's frame timings (spec M3-09, AC5): on stdout, and into
/// build/inbox-perf/frame-report.md, with the machine and display it ran on.
Future<void> _writeInboxReport(String table, Map<String, dynamic> data) async {
  final host = await _host();
  final rate = (data['refresh_rate'] as num).round();
  final text = [
    '- Machine: ${host.machine}',
    '- OS: ${host.os}',
    '- Display refresh rate: $rate Hz',
    '- Window: ${data['window']}',
    '- Build: profile (`just inbox-perf`), commit ${host.commit}, ${_today()}',
    '- Run: ${data['chats']} chats on a FakeCoreApi, ${data['pages']} pages '
        'of 50, from the top to the end and back, moving '
        '${(6000 / rate).round()} px every frame (6,000 px/s at $rate Hz), '
        '${data['seconds']} s',
    '- Frames drawn: '
        '${(data['frames_per_second'] as num).toStringAsFixed(1)} per second',
    '',
    table,
    '',
  ].join('\n');
  final file = File('build/inbox-perf/frame-report.md')
    ..createSync(recursive: true)
    ..writeAsStringSync(text);
  stdout
    ..writeln(text)
    ..writeln('Wrote the inbox frame timings to ${file.absolute.path}');
}

Future<void> _writeJumpReport(String table, Map<String, dynamic> data) async {
  final host = await _host();
  final rate = (data['refresh_rate'] as num).round();
  final step = (data['paging_step'] as num).round();
  final waits = [...(data['jump_waits'] as List).cast<int>()]..sort();
  final median = waits.isEmpty ? 0 : waits[(waits.length + 1) ~/ 2 - 1];
  _replaceSection(_jumpReport, _jumpBegin, _jumpEnd, [
    '',
    '- Machine: ${host.machine}',
    '- OS: ${host.os}',
    '- Display refresh rate: $rate Hz',
    '- Window: ${data['window']}',
    '- Build: profile (`just spike-jump`), commit ${host.commit}, ${_today()}',
    '- Each jump: from the call that starts it until the highlight has '
        'faded (about 1.7 s, so most frames only fade the highlight). The '
        'slowest frame of a jump is the first frame of its new layout.',
    '- Paging: after a jump to message 5,000, up 20 viewports and down 40, '
        'moving $step px every frame.',
    '- From the call to the new lists (the bridge round trip and the Dart '
        'work) over the ${waits.length} random, quote and date jumps: '
        'median $median ms, slowest ${waits.isEmpty ? 0 : waits.last} ms.',
    '',
    table,
    '',
  ]);
}

Future<void> _writeReport(String table, Map<String, dynamic> data) async {
  final file = File(_report);
  final text = file.readAsStringSync();
  final begin = text.indexOf(_begin);
  final end = text.indexOf(_end);
  if (begin < 0 || end < begin) {
    throw StateError('$_report has no $_begin … $_end markers');
  }
  final host = await _host();
  final machine = host.machine;
  final os = host.os;
  final commit = host.commit;
  final rate = (data['refresh_rate'] as num).round();
  final section = [
    _begin,
    '',
    '- Machine: $machine',
    '- OS: $os',
    '- Display refresh rate: $rate Hz',
    '- Window: ${data['window']}',
    '- Build: profile (`just spike-thread-perf`), commit $commit, '
        '${DateTime.now().toUtc().toIso8601String().substring(0, 10)}',
    '- Run: newest → oldest (loading 200 pages of 50) → newest, moving '
        '${(6000 / rate).round()} px every frame (6,000 px/s at $rate Hz), '
        '${data['seconds']} s',
    '- Frames drawn: '
        '${(data['frames_per_second'] as num).toStringAsFixed(1)} per second '
        '(the display refreshes $rate times a second)',
    '',
    table,
    '',
    _end,
  ].join('\n');
  file.writeAsStringSync(text.replaceRange(begin, end + _end.length, section));
  stdout.writeln('Wrote the frame timings to ${file.absolute.path}');
}
