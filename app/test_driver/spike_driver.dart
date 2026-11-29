// Host side of the spike runs (`flutter drive`, spec P0-10). The app runs
// sandboxed, so it sends its results here, and this writes them:
// - `frame_report`: into docs/spikes/P0-10-thread.md, between the
//   frame-timings markers, with the machine and display it ran on;
// - `screenshots`: PNGs into app/build/spike-screenshots/.
import 'dart:convert';
import 'dart:io';

import 'package:integration_test/integration_test_driver.dart';

const _report = '../docs/spikes/P0-10-thread.md';
const _begin = '<!-- frame-timings:begin -->';
const _end = '<!-- frame-timings:end -->';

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
  },
);

Future<String> _run(String command, List<String> args) async {
  try {
    final result = await Process.run(command, args);
    return (result.stdout as String).trim();
  } on ProcessException {
    return 'unknown';
  }
}

Future<void> _writeReport(String table, Map<String, dynamic> data) async {
  final file = File(_report);
  final text = file.readAsStringSync();
  final begin = text.indexOf(_begin);
  final end = text.indexOf(_end);
  if (begin < 0 || end < begin) {
    throw StateError('$_report has no $_begin … $_end markers');
  }
  final macOS = Platform.isMacOS;
  final machine = macOS
      ? '${await _run('sysctl', ['-n', 'hw.model'])}, '
            '${await _run('sysctl', ['-n', 'machdep.cpu.brand_string'])}'
      : Platform.localHostname;
  final os = macOS
      ? 'macOS ${await _run('sw_vers', ['-productVersion'])}'
      : Platform.operatingSystemVersion;
  final commit = await _run('git', ['rev-parse', '--short', 'HEAD']);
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
