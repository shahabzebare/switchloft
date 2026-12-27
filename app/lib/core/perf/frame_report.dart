import 'dart:ui' show FrameTiming;

/// p50, p90 and p99 of one frame phase, in milliseconds.
final class Percentiles {
  const Percentiles(this.p50, this.p90, this.p99);

  final double p50;
  final double p90;
  final double p99;
}

/// A summary of frame timings: the P0-10 thread spike's report (R11), for
/// the perf runs of the inbox (spec M3-09, AC5) and the thread (spec
/// M3-10, AC1).
final class FrameReport {
  /// From build and raster times in microseconds, one pair per frame.
  factory FrameReport.fromMicros({
    required List<int> buildUs,
    required List<int> rasterUs,
  }) {
    if (buildUs.length != rasterUs.length) {
      throw ArgumentError('one build and one raster time per frame');
    }
    return FrameReport._(List.of(buildUs), List.of(rasterUs));
  }

  /// From the engine's frame timings.
  factory FrameReport.fromTimings(List<FrameTiming> timings) =>
      FrameReport.fromMicros(
        buildUs: [for (final t in timings) t.buildDuration.inMicroseconds],
        rasterUs: [for (final t in timings) t.rasterDuration.inMicroseconds],
      );

  FrameReport._(this._buildUs, this._rasterUs)
    : build = _percentiles(_buildUs),
      raster = _percentiles(_rasterUs);

  final List<int> _buildUs;
  final List<int> _rasterUs;

  /// Build (UI thread) times.
  final Percentiles build;

  /// Raster thread times.
  final Percentiles raster;

  /// How many frames were measured.
  int get frames => _buildUs.length;

  /// How many frames have a build or raster time over [budgetMs]. Either
  /// one over budget drops a frame.
  int countOver(double budgetMs) {
    final budgetUs = budgetMs * 1000;
    var over = 0;
    for (var i = 0; i < frames; i++) {
      if (_buildUs[i] > budgetUs || _rasterUs[i] > budgetUs) over++;
    }
    return over;
  }

  /// The share (0 to 1) of frames whose build or raster time is over
  /// [budgetMs].
  double shareOver(double budgetMs) =>
      frames == 0 ? 0 : countOver(budgetMs) / frames;

  /// The slowest build time, in milliseconds; 0 with no frames.
  double get slowestBuild => _slowest(_buildUs);

  /// The slowest raster time, in milliseconds; 0 with no frames.
  double get slowestRaster => _slowest(_rasterUs);

  /// The numbers as Markdown: a percentile table, the frame count, how
  /// many frames are over 16.7 ms (a count, since a rounded share hides a
  /// single slow frame), and the slowest build and raster times. On a
  /// display faster than 60 Hz, also the frames over that display's own
  /// frame time.
  String toMarkdown({required double refreshRate}) {
    String ms(double value) => value.toStringAsFixed(1);
    String share(double budget) =>
        '${countOver(budget)} of $frames '
        '(${(shareOver(budget) * 100).toStringAsFixed(1)} %)';
    final hz = refreshRate.round();
    final lines = [
      '| Phase | p50 (ms) | p90 (ms) | p99 (ms) |',
      '|---|---|---|---|',
      '| Build | ${ms(build.p50)} | ${ms(build.p90)} | ${ms(build.p99)} |',
      '| Raster | ${ms(raster.p50)} | ${ms(raster.p90)} | ${ms(raster.p99)} |',
      '',
      '- Frames measured: $frames',
      '- Frames with build or raster time over 16.7 ms: ${share(1000 / 60)}',
      if (hz > 61)
        '- Frames with build or raster time over ${ms(1000 / hz)} ms '
            '(one frame at $hz Hz): ${share(1000 / hz)}',
      '- Slowest frame: build ${ms(slowestBuild)} ms, '
          'raster ${ms(slowestRaster)} ms',
    ];
    return lines.join('\n');
  }

  static double _slowest(List<int> micros) =>
      micros.isEmpty ? 0 : micros.reduce((a, b) => a > b ? a : b) / 1000;

  /// Nearest-rank percentiles, in milliseconds.
  static Percentiles _percentiles(List<int> micros) {
    if (micros.isEmpty) return const Percentiles(0, 0, 0);
    final sorted = [...micros]..sort();
    double at(int percent) {
      final rank = (percent * sorted.length + 99) ~/ 100; // ceil, in ints
      return sorted[rank - 1] / 1000;
    }

    return Percentiles(at(50), at(90), at(99));
  }
}
