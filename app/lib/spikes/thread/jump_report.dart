import 'dart:math' as math;
import 'dart:ui' show FrameTiming;

import 'frame_report.dart';

// Spike code (P0-11, #12): frame timings of jumps, for the report.

/// The frames drawn from one jump until it settled.
final class JumpRun {
  JumpRun({required this.buildUs, required this.rasterUs}) {
    if (buildUs.length != rasterUs.length) {
      throw ArgumentError('one build and one raster time per frame');
    }
  }

  factory JumpRun.fromTimings(List<FrameTiming> timings) => JumpRun(
    buildUs: [for (final t in timings) t.buildDuration.inMicroseconds],
    rasterUs: [for (final t in timings) t.rasterDuration.inMicroseconds],
  );

  /// Build (UI thread) and raster times, in microseconds, one pair per
  /// frame.
  final List<int> buildUs;
  final List<int> rasterUs;

  int get frames => buildUs.length;

  /// The slowest build: usually the first frame of the new layout.
  int get slowestBuildUs => buildUs.fold(0, math.max);

  int get slowestRasterUs => rasterUs.fold(0, math.max);
}

/// Every run of one kind of jump, such as "Random message".
final class JumpKind {
  JumpKind(this.name, this.runs);

  final String name;
  final List<JumpRun> runs;

  /// All frames of all runs together.
  FrameReport get all => FrameReport.fromMicros(
    buildUs: [for (final run in runs) ...run.buildUs],
    rasterUs: [for (final run in runs) ...run.rasterUs],
  );

  /// The median and the worst of each run's slowest build, in ms.
  ({double median, double max}) get slowestBuild =>
      _medianAndMax([for (final run in runs) run.slowestBuildUs]);

  /// The median and the worst of each run's slowest raster, in ms.
  ({double median, double max}) get slowestRaster =>
      _medianAndMax([for (final run in runs) run.slowestRasterUs]);

  static ({double median, double max}) _medianAndMax(List<int> micros) {
    if (micros.isEmpty) return (median: 0, max: 0);
    final sorted = [...micros]..sort();
    final rank = (50 * sorted.length + 99) ~/ 100; // nearest rank
    return (median: sorted[rank - 1] / 1000, max: sorted.last / 1000);
  }
}

/// A Markdown table with a row per kind of jump. On a display faster than
/// 60 Hz, it also gives the share of frames over that display's frame time.
String jumpTimingsMarkdown(
  List<JumpKind> kinds, {
  required double refreshRate,
}) {
  final fast = refreshRate > 61;
  final frameMs = 1000 / refreshRate;
  String ms(double value) => value.toStringAsFixed(1);
  String share(FrameReport report, double budget) =>
      '${(report.shareOver(budget) * 100).toStringAsFixed(1)} %';
  final header = [
    'Jump',
    'Jumps',
    'Frames',
    'Build p50 / p90 / p99 (ms)',
    'Raster p50 / p90 / p99 (ms)',
    'Slowest build per jump, median / max (ms)',
    'Slowest raster per jump, median / max (ms)',
    'Over 16.7 ms',
    if (fast) 'Over ${ms(frameMs)} ms',
  ];
  String row(List<String> cells) => '| ${cells.join(' | ')} |';
  return [
    row(header),
    '|${List.filled(header.length, '---').join('|')}|',
    for (final kind in kinds)
      if (kind.all case final all when all.frames > 0)
        row([
          kind.name,
          '${kind.runs.length}',
          '${all.frames}',
          '${ms(all.build.p50)} / ${ms(all.build.p90)} / ${ms(all.build.p99)}',
          '${ms(all.raster.p50)} / ${ms(all.raster.p90)} / '
              '${ms(all.raster.p99)}',
          '${ms(kind.slowestBuild.median)} / ${ms(kind.slowestBuild.max)}',
          '${ms(kind.slowestRaster.median)} / ${ms(kind.slowestRaster.max)}',
          share(all, 16.7),
          if (fast) share(all, frameMs),
        ])
      else
        row([
          kind.name,
          '${kind.runs.length}',
          '0',
          for (var i = 3; i < header.length; i++) '–',
        ]),
  ].join('\n');
}
