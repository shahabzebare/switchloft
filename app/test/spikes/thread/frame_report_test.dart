import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/spikes/thread/frame_report.dart';

void main() {
  const ms = 1000; // microseconds

  test('percentiles use the nearest rank (R11)', () {
    final values = [for (var i = 100; i >= 1; i--) i * ms]; // any order
    final report = FrameReport.fromMicros(buildUs: values, rasterUs: values);
    expect(report.frames, 100);
    expect(report.build.p50, 50.0);
    expect(report.build.p90, 90.0);
    expect(report.build.p99, 99.0);
    expect(report.raster.p99, 99.0);
  });

  test('small samples round the rank up (R11)', () {
    final report = FrameReport.fromMicros(
      buildUs: [1 * ms, 2 * ms, 3 * ms],
      rasterUs: [1500, 1500, 1500],
    );
    expect(report.build.p50, 2.0);
    expect(report.build.p90, 3.0);
    expect(report.raster.p50, 1.5);
  });

  test('a frame is over budget when build or raster is (R11)', () {
    final report = FrameReport.fromMicros(
      buildUs: [10 * ms, 20 * ms, 5 * ms, 5 * ms],
      rasterUs: [5 * ms, 5 * ms, 17 * ms, 8 * ms],
    );
    expect(report.shareOver(1000 / 60), 0.5);
    expect(report.shareOver(8.3), 0.75);
    expect(report.countOver(1000 / 60), 2);
    expect(report.countOver(8.3), 3);
  });

  test('no frames gives zeros, not an error', () {
    final report = FrameReport.fromMicros(buildUs: [], rasterUs: []);
    expect(report.frames, 0);
    expect(report.build.p99, 0);
    expect(report.shareOver(16.7), 0);
    expect(report.countOver(16.7), 0);
    expect(
      report.toMarkdown(refreshRate: 60),
      contains('Slowest frame: build 0.0 ms, raster 0.0 ms'),
    );
  });

  test('build and raster lists must match', () {
    expect(
      () => FrameReport.fromMicros(buildUs: [1], rasterUs: []),
      throwsArgumentError,
    );
  });

  test('the markdown table has every number the spec asks for (R11)', () {
    final report = FrameReport.fromMicros(
      buildUs: [for (var i = 1; i <= 100; i++) i * 100],
      rasterUs: [for (var i = 1; i <= 100; i++) i * 200],
    );
    final md = report.toMarkdown(refreshRate: 120);
    expect(md, contains('| Build | 5.0 | 9.0 | 9.9 |'));
    expect(md, contains('| Raster | 10.0 | 18.0 | 19.8 |'));
    expect(md, contains('Frames measured: 100'));
    expect(md, contains('over 16.7 ms: 17 of 100 (17.0 %)'));
    expect(
      md,
      contains('over 8.3 ms (one frame at 120 Hz): 59 of 100 (59.0 %)'),
    );
    expect(md, contains('Slowest frame: build 10.0 ms, raster 20.0 ms'));
  });

  test(
    'one slow frame in thousands still shows in the markdown (M3-09, AC5)',
    () {
      // A rounded share alone reads 0.0 % for 1 frame in 3,000.
      final report = FrameReport.fromMicros(
        buildUs: [for (var i = 0; i < 3000; i++) i == 1234 ? 17 * ms : 2 * ms],
        rasterUs: [for (var i = 0; i < 3000; i++) ms],
      );
      final md = report.toMarkdown(refreshRate: 60);
      expect(md, contains('over 16.7 ms: 1 of 3000 (0.0 %)'));
      expect(md, contains('Slowest frame: build 17.0 ms, raster 1.0 ms'));
    },
  );

  test('at 60 Hz the markdown has one budget line', () {
    final report = FrameReport.fromMicros(buildUs: [ms], rasterUs: [ms]);
    final md = report.toMarkdown(refreshRate: 60);
    expect(md, contains('over 16.7 ms'));
    expect(md, isNot(contains('one frame at')));
  });
}
