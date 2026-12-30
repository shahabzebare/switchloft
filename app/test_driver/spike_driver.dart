// Host side of the `flutter drive` runs (the P0-10 spike's method, used by
// specs M3-09 and M3-10). The app runs sandboxed, so it sends its results
// here, and this writes them:
// - `screenshots`: PNGs into app/build/spike-screenshots/;
// - `inbox_frame_report`: the inbox's frame timings (spec M3-09, AC5),
//   printed and written to app/build/inbox-perf/frame-report.md;
// - `thread_frame_report`: the thread's frame timings (spec M3-10, AC1),
//   printed and written to app/build/thread-perf/frame-report.md;
// - `thread_latency_report`: event to bubble in the thread (spec M3-10,
//   AC7), printed and written to app/build/thread-perf/latency-report.md.
// The thread spike's reports into docs/spikes/ went with the spike (#73).
import 'dart:convert';
import 'dart:io';

import 'package:integration_test/integration_test_driver.dart';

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
    if (data['inbox_frame_report'] case final String table) {
      await _writeInboxReport(table, data);
    }
    if (data['thread_frame_report'] case final String table) {
      await _writeThreadReport(table, data);
    }
    if (data['thread_latency_report'] case final String table) {
      await _writeLatencyReport(table, data);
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

String _today() => DateTime.now().toUtc().toIso8601String().substring(0, 10);

/// Prints [lines] and writes them to [path].
void _write(String path, List<String> lines, String what) {
  final text = lines.join('\n');
  final file = File(path)
    ..createSync(recursive: true)
    ..writeAsStringSync(text);
  stdout
    ..writeln(text)
    ..writeln('Wrote $what to ${file.absolute.path}');
}

/// The inbox's frame timings (spec M3-09, AC5), with the machine and display
/// it ran on.
Future<void> _writeInboxReport(String table, Map<String, dynamic> data) async {
  final host = await _host();
  final rate = (data['refresh_rate'] as num).round();
  _write('build/inbox-perf/frame-report.md', [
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
  ], 'the inbox frame timings');
}

/// The thread's frame timings (spec M3-10, AC1), with the machine and
/// display it ran on, and how far the first visible message moved at the
/// thread's page loads, drops and re-anchors.
Future<void> _writeThreadReport(String table, Map<String, dynamic> data) async {
  final host = await _host();
  final rate = (data['refresh_rate'] as num).round();
  _write('build/thread-perf/frame-report.md', [
    '- Machine: ${host.machine}',
    '- OS: ${host.os}',
    '- Display refresh rate: $rate Hz',
    '- Window: ${data['window']}',
    '- Build: profile (`just thread-perf`), commit ${host.commit}, '
        '${_today()}',
    '- Run: ${data['messages']} messages on a FakeCoreApi, '
        '${data['pages']} pages of 50, from the newest to the oldest and '
        'back, moving ${(6000 / rate).round()} px every frame (6,000 px/s '
        'at $rate Hz), ${data['seconds']} s',
    '- Frames drawn: '
        '${(data['frames_per_second'] as num).toStringAsFixed(1)} per second',
    '- Most messages held at once: ${data['most_held']}',
    '- Layout changes watched (pages, drops, re-anchors): '
        '${data['layout_changes']}; the first visible message moved at most '
        '${(data['largest_move'] as num).toStringAsFixed(2)} px',
    '',
    table,
    '',
  ], 'the thread frame timings');
}

/// Event to bubble in the thread (spec M3-10, AC7).
Future<void> _writeLatencyReport(
  String table,
  Map<String, dynamic> data,
) async {
  final host = await _host();
  final rate = (data['refresh_rate'] as num).round();
  _write('build/thread-perf/latency-report.md', [
    '- Machine: ${host.machine}',
    '- OS: ${host.os}',
    '- Display refresh rate: $rate Hz',
    '- Build: profile (`just thread-latency`), commit ${host.commit}, '
        '${_today()}',
    '- From FakeCoreApi.push of one MessagesChanged to the end of the first '
        'frame that lays out its bubble, at the bottom of the thread. The '
        "bridge's 16 ms coalescing window comes on top.",
    '',
    table,
    '',
  ], 'the thread latency');
}
