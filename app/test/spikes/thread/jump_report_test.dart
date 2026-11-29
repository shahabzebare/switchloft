import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/spikes/thread/jump_report.dart';

void main() {
  JumpRun run(List<int> buildMs, List<int> rasterMs) => JumpRun(
    buildUs: [for (final ms in buildMs) ms * 1000],
    rasterUs: [for (final ms in rasterMs) ms * 1000],
  );

  test('a run knows its slowest frame in each phase', () {
    final jump = run([2, 9, 1], [3, 1, 7]);
    expect(jump.frames, 3);
    expect(jump.slowestBuildUs, 9000);
    expect(jump.slowestRasterUs, 7000);
    expect(run([], []).slowestBuildUs, 0);
  });

  test('a run needs a raster time for every build time', () {
    expect(() => JumpRun(buildUs: [1, 2], rasterUs: [1]), throwsArgumentError);
  });

  test('a kind sums its runs and takes the median and the worst of the '
      'slowest frames', () {
    final kind = JumpKind('Random message', [
      run([1, 2, 10], [1, 1, 4]),
      run([1, 1, 20], [1, 2, 6]),
      run([2, 1, 30], [1, 1, 8]),
    ]);
    expect(kind.all.frames, 9);
    expect(kind.slowestBuild, (median: 20.0, max: 30.0));
    expect(kind.slowestRaster, (median: 6.0, max: 8.0));
  });

  test('the markdown has a row per kind, and counts the frames over 16.7 ms '
      'and, on a 75 Hz display, over 13.3 ms', () {
    final markdown = jumpTimingsMarkdown([
      JumpKind('Random message', [
        run([1, 2, 15], [1, 1, 4]),
        run([1, 1, 20], [1, 2, 6]),
      ]),
      JumpKind('Date', [
        run([3], [2]),
      ]),
    ], refreshRate: 75);
    final lines = markdown.split('\n');
    expect(
      lines[0],
      '| Jump | Jumps | Frames | Build p50 / p90 / p99 (ms) '
      '| Raster p50 / p90 / p99 (ms) | Slowest build per jump, median / max '
      '(ms) | Slowest raster per jump, median / max (ms) '
      '| Frames over 16.7 ms | Frames over 13.3 ms |',
    );
    expect(lines[1], '|---|---|---|---|---|---|---|---|---|');
    expect(
      lines[2],
      '| Random message | 2 | 6 | 1.0 / 20.0 / 20.0 | 1.0 / 6.0 / 6.0 '
      '| 15.0 / 20.0 | 4.0 / 6.0 | 1 | 2 |',
    );
    expect(
      lines[3],
      '| Date | 1 | 1 | 3.0 / 3.0 / 3.0 | 2.0 / 2.0 / 2.0 | 3.0 / 3.0 '
      '| 2.0 / 2.0 | 0 | 0 |',
    );
  });

  test('at 60 Hz there is no extra column, and an empty kind shows dashes', () {
    final markdown = jumpTimingsMarkdown([
      JumpKind('Latest', const []),
    ], refreshRate: 60);
    final lines = markdown.split('\n');
    expect(lines[0], endsWith('| Frames over 16.7 ms |'));
    expect(lines[1], '|---|---|---|---|---|---|---|---|');
    expect(lines[2], '| Latest | 0 | 0 | – | – | – | – | – |');
  });
}
