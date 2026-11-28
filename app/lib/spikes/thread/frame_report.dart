/// p50, p90 and p99 of one frame phase, in milliseconds.
final class Percentiles {
  const Percentiles(this.p50, this.p90, this.p99);
  final double p50;
  final double p90;
  final double p99;
}

/// Frame timing summary for the thread spike (spec P0-10, R11). Stub.
final class FrameReport {
  FrameReport.fromMicros({
    required List<int> buildUs,
    required List<int> rasterUs,
  });

  int get frames => -1;
  Percentiles get build => const Percentiles(-1, -1, -1);
  Percentiles get raster => const Percentiles(-1, -1, -1);
  double shareOver(double budgetMs) => -1;
  String toMarkdown({required double refreshRate}) => '';
}
